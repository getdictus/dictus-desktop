//! macOS and Windows: both tracks through cpal 0.16, the app's audio library.

use super::{Feed, Source};
use crate::meeting::{MeetingError, Track};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};

pub fn open(track: Track, feed: Feed) -> Result<Source, MeetingError> {
    let host = cpal::default_host();
    match track {
        Track::Me => {
            let device = host
                .default_input_device()
                .ok_or(MeetingError::NoDevice { track })?;
            let config = device
                .default_input_config()
                .map_err(|e| failed(track, e))?;
            let (device, rate, stream) = start(track, &device, config, feed)?;
            Ok(Source {
                device,
                rate,
                _keep: Box::new(stream),
            })
        }
        Track::Others => others(&host, feed),
    }
}

/// WASAPI records a render endpoint as loopback when an input stream is built on it
/// (`AUDCLNT_STREAMFLAGS_LOOPBACK`, cpal 0.16 `host/wasapi/device.rs`). No permission is asked.
#[cfg(target_os = "windows")]
fn others(host: &cpal::Host, feed: Feed) -> Result<Source, MeetingError> {
    let track = Track::Others;
    let device = host
        .default_output_device()
        .ok_or(MeetingError::NoDevice { track })?;
    let config = device
        .default_output_config()
        .map_err(|e| failed(track, e))?;
    let (device, rate, stream) = start(track, &device, config, feed)?;
    Ok(Source {
        device,
        rate,
        _keep: Box::new(stream),
    })
}

/// A private process tap of the default output, wrapped in an aggregate device that only this
/// process sees, then opened by cpal like any input.
#[cfg(target_os = "macos")]
fn others(host: &cpal::Host, feed: Feed) -> Result<Source, MeetingError> {
    let track = Track::Others;
    let tap = super::macos_tap::Tap::on_default_output()
        .map_err(|message| MeetingError::OpenFailed { track, message })?;
    // Core Audio publishes the new device asynchronously: it can be missing from the list for
    // a moment after creation.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    let device = loop {
        let found = host
            .input_devices()
            .map_err(|e| failed(track, e))?
            .find(|d| d.name().is_ok_and(|n| n == tap.name()));
        match found {
            Some(device) => break device,
            None if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(50))
            }
            None => {
                return Err(MeetingError::OpenFailed {
                    track,
                    message: "the system audio tap was created but is not listed as an input"
                        .into(),
                })
            }
        }
    };
    let config = device
        .default_input_config()
        .map_err(|e| failed(track, e))?;
    let (_, rate, stream) = start(track, &device, config, feed)?;
    Ok(Source {
        device: tap.output_name().to_owned(),
        rate,
        // The stream stops before the tap it reads from is destroyed.
        _keep: Box::new((stream, tap)),
    })
}

fn start(
    track: Track,
    device: &cpal::Device,
    config: cpal::SupportedStreamConfig,
    feed: Feed,
) -> Result<(String, u32, cpal::Stream), MeetingError> {
    let name = device.name().unwrap_or_else(|_| "?".into());
    let rate = config.sample_rate().0;
    let format = config.sample_format();
    let config: cpal::StreamConfig = config.into();
    let stream = match format {
        SampleFormat::F32 => build::<f32>(device, &config, feed),
        SampleFormat::I16 => build::<i16>(device, &config, feed),
        SampleFormat::I32 => build::<i32>(device, &config, feed),
        SampleFormat::U16 => build::<u16>(device, &config, feed),
        SampleFormat::U8 => build::<u8>(device, &config, feed),
        other => {
            return Err(MeetingError::OpenFailed {
                track,
                message: format!("unsupported sample format {other}"),
            })
        }
    }
    .map_err(|e| failed(track, e))?;
    stream.play().map_err(|e| failed(track, e))?;
    log::info!("meeting: {track:?} from {name}, {rate} Hz, {format}");
    Ok((name, rate, stream))
}

fn build<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    feed: Feed,
) -> Result<cpal::Stream, cpal::BuildStreamError>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = config.channels as usize;
    let errors = feed.clone();
    device.build_input_stream(
        config,
        move |data: &[T], _: &cpal::InputCallbackInfo| {
            feed.send_frames(data.iter().map(|s| s.to_sample::<f32>()), channels)
        },
        move |e| errors.stream_error(e),
        None,
    )
}

fn failed(track: Track, e: impl std::fmt::Display) -> MeetingError {
    MeetingError::OpenFailed {
        track,
        message: e.to_string(),
    }
}
