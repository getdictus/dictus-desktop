//! Linux: both tracks through the PulseAudio protocol, which PipeWire desktops serve through
//! `pipewire-pulse`. "Others" is the monitor source of the default sink. The `pulseaudio` crate
//! is pure Rust (the one cpal 0.18 uses): no libpulse at build or run time, and no permission.
//!
//! Two lessons from the #119 spike, kept here:
//! - Ask for 20 ms fragments. The server's default delivers about 2 s at a time, which delays
//!   the first frame by seconds and hides gaps.
//! - Without `~/.config/pulse/cookie`, the crate sends an empty cookie that `pipewire-pulse`
//!   rejects. A fresh account may not have that file yet; a 256-byte cookie (the protocol's
//!   length) is then sent from memory, without writing to the user's home.

use super::{Feed, Source};
use crate::meeting::{MeetingError, Track, OUT_RATE};
use futures::executor::block_on;
use pulseaudio::protocol;
use std::ffi::CString;

const COOKIE_LEN: usize = 256;
const FRAGMENT_MS: u32 = 20;

pub fn open(track: Track, feed: Feed) -> Result<Source, MeetingError> {
    let failed = |e: &dyn std::fmt::Display| MeetingError::OpenFailed {
        track,
        message: e.to_string(),
    };
    let client = connect().map_err(|e| failed(&e))?;
    let server = block_on(client.server_info()).map_err(|e| failed(&e))?;
    let (index, device) = match track {
        Track::Me => {
            let name = server
                .default_source_name
                .ok_or(MeetingError::NoDevice { track })?;
            let source = block_on(client.source_info_by_name(name)).map_err(|e| failed(&e))?;
            (source.index, label(source.description, &source.name))
        }
        Track::Others => {
            let name = server
                .default_sink_name
                .ok_or(MeetingError::NoDevice { track })?;
            let sink = block_on(client.sink_info_by_name(name)).map_err(|e| failed(&e))?;
            let index = sink
                .monitor_source_index
                .ok_or_else(|| MeetingError::OpenFailed {
                    track,
                    message: format!("the default sink {:?} has no monitor source", sink.name),
                })?;
            (index, label(sink.description, &sink.name))
        }
    };

    // Mono f32 at 16 kHz: the server downmixes and resamples, so this track needs neither.
    let fragment = OUT_RATE / 1000 * FRAGMENT_MS * 4;
    let params = protocol::RecordStreamParams {
        sample_spec: protocol::SampleSpec {
            format: protocol::SampleFormat::Float32Le,
            channels: 1,
            sample_rate: OUT_RATE,
        },
        channel_map: protocol::ChannelMap::mono(),
        source_index: Some(index),
        buffer_attr: protocol::stream::BufferAttr {
            fragment_size: fragment,
            ..Default::default()
        },
        flags: protocol::stream::StreamFlags {
            adjust_latency: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let sink = move |bytes: &[u8]| {
        let samples = bytes
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        feed.send_frames(samples, 1);
    };
    let stream = block_on(client.create_record_stream(params, sink)).map_err(|e| failed(&e))?;
    log::info!("meeting: {track:?} from {device}, {OUT_RATE} Hz");
    Ok(Source {
        device,
        rate: OUT_RATE,
        // The stream is deleted before the connection closes.
        _keep: Box::new((stream, client)),
    })
}

fn connect() -> Result<pulseaudio::Client, String> {
    let socket_path =
        pulseaudio::socket_path_from_env().ok_or("no PulseAudio or PipeWire server found")?;
    let socket = std::os::unix::net::UnixStream::connect(&socket_path)
        .map_err(|e| format!("cannot connect to {}: {e}", socket_path.display()))?;
    let cookie = pulseaudio::cookie_path_from_env()
        .and_then(|path| std::fs::read(path).ok())
        .filter(|cookie| !cookie.is_empty())
        .unwrap_or_else(|| vec![0; COOKIE_LEN]);
    pulseaudio::Client::new_unix(c"Dictus meeting", socket, Some(cookie)).map_err(|e| e.to_string())
}

fn label(description: Option<CString>, name: &CString) -> String {
    description
        .unwrap_or_else(|| name.clone())
        .to_string_lossy()
        .into_owned()
}
