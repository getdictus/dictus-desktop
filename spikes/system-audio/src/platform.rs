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
    //! CoreAudio. "others" is a loopback capture of the default output device: cpal 0.18 builds
    //! an input stream on an output-only device by creating a private Core Audio process tap of
    //! all processes on that device, wrapped in a private aggregate device (macOS 14.6+,
    //! `src/host/coreaudio/macos/loopback.rs` in cpal 0.18.2). The microphone needs the
    //! Microphone permission and the tap needs System Audio Recording (kTCCServiceAudioCapture),
    //! both granted to the app that launched the process. Until the user answers the prompt,
    //! `build_input_stream` blocks.
    use super::{label, Source};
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
            label: label(&device),
            device,
            config,
        })
    }

    pub fn others(host: &cpal::Host) -> Result<Source> {
        let device = host.default_output_device().context("no default output")?;
        // cpal taps the device only when it has no input of its own. A device with both (some
        // USB or Bluetooth headsets) would open its microphone instead of the system audio.
        if device.supported_input_configs()?.next().is_some() {
            bail!(
                "default output {} also has an input: cpal would record that input, not a tap",
                label(&device)
            );
        }
        // Open with the output's own config: cpal sets the physical format of the device to the
        // stream config, so any other rate would change what the speakers play at.
        let config = device.default_output_config()?;
        Ok(Source {
            label: label(&device),
            device,
            config,
        })
    }
}
