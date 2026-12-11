//! Where "me" and "others" come from on each OS. Everything else is shared.

use anyhow::Result;
use cpal::traits::{DeviceTrait, HostTrait};

/// A capture source: the device and the config to open it with.
pub struct Source {
    pub device: cpal::Device,
    pub config: cpal::SupportedStreamConfig,
    pub label: String,
}

pub fn list_devices() -> Result<()> {
    let host = imp::host()?;
    println!("host: {:?}", host.id());
    for d in host.devices()? {
        let id = d.id().map(|i| i.to_string()).unwrap_or_default();
        let input = d.default_input_config().ok();
        let output = d.default_output_config().ok();
        println!("{id}\n  input: {input:?}\n  output: {output:?}");
    }
    Ok(())
}

pub fn sources() -> Result<(Source, Source)> {
    let host = imp::host()?;
    Ok((imp::me(&host)?, imp::others(&host)?))
}

pub fn buffer_size(config: &cpal::SupportedStreamConfig) -> cpal::BufferSize {
    imp::buffer_size(config)
}

fn label(device: &cpal::Device) -> String {
    device
        .id()
        .map(|i| i.to_string())
        .unwrap_or_else(|_| "?".into())
}

#[cfg(target_os = "linux")]
mod imp {
    //! PulseAudio protocol (served by pipewire-pulse on PipeWire desktops). "others" is the
    //! monitor source of the default sink. cpal's pulseaudio host is pure Rust: no libpulse.
    use super::{label, Source};
    use anyhow::{anyhow, Context, Result};
    use cpal::traits::{DeviceTrait, HostTrait};

    pub fn host() -> Result<cpal::Host> {
        cpal::host_from_id(cpal::HostId::PulseAudio).context("PulseAudio server not reachable")
    }

    /// 20 ms. cpal's PulseAudio default delivers about 2 s per callback, which hides drift
    /// under delivery jitter and delays the first frame by seconds.
    pub fn buffer_size(config: &cpal::SupportedStreamConfig) -> cpal::BufferSize {
        match *config.buffer_size() {
            cpal::SupportedBufferSize::Range { min, max } => {
                cpal::BufferSize::Fixed((config.sample_rate() / 50).clamp(min, max))
            }
            cpal::SupportedBufferSize::Unknown => cpal::BufferSize::Default,
        }
    }

    pub fn me(host: &cpal::Host) -> Result<Source> {
        let device = host.default_input_device().context("no default source")?;
        let config = device.default_input_config()?;
        Ok(Source {
            label: label(&device),
            device,
            config,
        })
    }

    pub fn others(host: &cpal::Host) -> Result<Source> {
        let sink = host.default_output_device().context("no default sink")?;
        let sink_name = sink.id()?.id().to_owned();
        // PulseAudio and pipewire-pulse both name a sink's monitor "<sink>.monitor".
        let id = cpal::DeviceId::new(cpal::HostId::PulseAudio, format!("{sink_name}.monitor"));
        let device = host
            .device_by_id(&id)
            .ok_or_else(|| anyhow!("no monitor source {id} for default sink {sink_name}"))?;
        let config = device.default_input_config()?;
        Ok(Source {
            label: label(&device),
            device,
            config,
        })
    }
}

#[cfg(target_os = "windows")]
mod imp {
    //! WASAPI. "others" is a loopback capture of the default render endpoint: cpal sets
    //! AUDCLNT_STREAMFLAGS_LOOPBACK when an input stream is built on a render device.
    use super::{label, Source};
    use anyhow::{Context, Result};
    use cpal::traits::{DeviceTrait, HostTrait};

    pub fn host() -> Result<cpal::Host> {
        Ok(cpal::default_host())
    }

    /// WASAPI reports a single size, the device period (10 ms). A ring buffer of one period
    /// overran 79 times in 20 s in the test VM, so keep cpal's default.
    pub fn buffer_size(_: &cpal::SupportedStreamConfig) -> cpal::BufferSize {
        cpal::BufferSize::Default
    }

    pub fn me(host: &cpal::Host) -> Result<Source> {
        let device = host
            .default_input_device()
            .context("no default capture endpoint")?;
        let config = device.default_input_config()?;
        Ok(Source {
            label: label(&device),
            device,
            config,
        })
    }

    pub fn others(host: &cpal::Host) -> Result<Source> {
        let device = host
            .default_output_device()
            .context("no default render endpoint")?;
        let config = device.default_output_config()?;
        Ok(Source {
            label: label(&device),
            device,
            config,
        })
    }
}

#[cfg(target_os = "macos")]
mod imp {
    //! TODO(#119, macOS step on a Mac): cpal 0.18 CoreAudio documents loopback recording on
    //! macOS 14.6+ (a Core Audio process tap behind an aggregate device) when an input stream is
    //! built on an output device, like WASAPI. Try `others` = default_output_device() +
    //! default_output_config() first, then record what the "Screen & System Audio Recording"
    //! permission prompt looks like and what a denied permission returns.
    use super::Source;
    use anyhow::{bail, Context, Result};
    use cpal::traits::{DeviceTrait, HostTrait};

    pub fn host() -> Result<cpal::Host> {
        Ok(cpal::default_host())
    }

    pub fn buffer_size(_: &cpal::SupportedStreamConfig) -> cpal::BufferSize {
        cpal::BufferSize::Default
    }

    pub fn me(host: &cpal::Host) -> Result<Source> {
        let device = host.default_input_device().context("no default input")?;
        let config = device.default_input_config()?;
        Ok(Source {
            label: super::label(&device),
            device,
            config,
        })
    }

    pub fn others(_host: &cpal::Host) -> Result<Source> {
        bail!("macOS system audio capture is not implemented yet (issue #119, macOS step)")
    }
}
