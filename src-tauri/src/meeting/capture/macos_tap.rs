//! A Core Audio process tap of the default output: every process's audio on that device, before
//! it reaches the speakers. Ported from cpal 0.18.2 `host/coreaudio/macos/loopback.rs`.
//!
//! Creating the tap needs the System Audio Recording permission (`kTCCServiceAudioCapture`) for
//! the app. macOS asks on first use and the call waits for the answer, so it runs off the UI
//! thread with a timeout (see `session.rs`).
//!
//! The tap API exists from macOS 14.2; the app supports 10.15. `AudioHardwareCreateProcessTap`
//! and `AudioHardwareDestroyProcessTap` are looked up at run time rather than linked, so the app
//! still launches on older systems, and `CATapDescription` is an Objective-C class that objc2
//! looks up at run time too.

use objc2::rc::Retained;
use objc2::runtime::AnyClass;
use objc2::AnyThread;
use objc2_core_audio::{
    kAudioAggregateDeviceNameKey, kAudioAggregateDeviceTapAutoStartKey,
    kAudioAggregateDeviceTapListKey, kAudioAggregateDeviceUIDKey, kAudioDevicePropertyDeviceUID,
    kAudioEndPointDeviceIsPrivateKey, kAudioHardwarePropertyDefaultOutputDevice,
    kAudioObjectPropertyElementMain, kAudioObjectPropertyName, kAudioObjectPropertyScopeGlobal,
    kAudioObjectSystemObject, kAudioSubTapDriftCompensationKey, kAudioSubTapUIDKey,
    AudioHardwareCreateAggregateDevice, AudioHardwareDestroyAggregateDevice,
    AudioObjectGetPropertyData, AudioObjectID, AudioObjectPropertyAddress,
    AudioObjectPropertySelector, CATapDescription, CATapMuteBehavior,
};
use objc2_core_foundation::{CFArray, CFBoolean, CFDictionary, CFRetained, CFString, CFType};
use objc2_foundation::{NSArray, NSString};
use std::ffi::{c_void, CStr};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU32, Ordering};

type CreateProcessTap = unsafe extern "C" fn(*const CATapDescription, *mut AudioObjectID) -> i32;
type DestroyProcessTap = unsafe extern "C" fn(AudioObjectID) -> i32;

static INSTANCE: AtomicU32 = AtomicU32::new(0);

pub struct Tap {
    tap: AudioObjectID,
    aggregate: AudioObjectID,
    name: String,
    output_name: String,
    destroy_tap: DestroyProcessTap,
}

impl Tap {
    pub fn on_default_output() -> Result<Self, String> {
        const TOO_OLD: &str = "recording system audio needs macOS 14.2 or later";
        let create_tap: CreateProcessTap =
            symbol(c"AudioHardwareCreateProcessTap").ok_or(TOO_OLD)?;
        let destroy_tap: DestroyProcessTap =
            symbol(c"AudioHardwareDestroyProcessTap").ok_or(TOO_OLD)?;
        if AnyClass::get(c"CATapDescription").is_none() {
            return Err(TOO_OLD.into());
        }

        let output: AudioObjectID = property(
            kAudioObjectSystemObject as AudioObjectID,
            kAudioHardwarePropertyDefaultOutputDevice,
        )?;
        if output == 0 {
            return Err("no default output device".into());
        }
        let output_uid = cf_string_property(output, kAudioDevicePropertyDeviceUID)?;
        let output_name = cf_string_property(output, kAudioObjectPropertyName)
            .map(|n| n.to_string())
            .unwrap_or_else(|_| output_uid.to_string());

        let instance = format!(
            "{}.{}",
            std::process::id(),
            INSTANCE.fetch_add(1, Ordering::Relaxed)
        );
        // SAFETY: CATapDescription exists (checked above); the arguments are valid objects.
        let description = unsafe {
            CATapDescription::initWithProcesses_andDeviceUID_withStream(
                CATapDescription::alloc(),
                &NSArray::new(),
                as_ns_string(&output_uid),
                0,
            )
        };
        // SAFETY: plain property setters on a live object.
        unsafe {
            // Taps every process (an empty exclusion list), and the speakers still play.
            description.setExclusive(true);
            description.setMuteBehavior(CATapMuteBehavior::Unmuted);
            description.setPrivate(true);
            description.setName(&NSString::from_str(&format!("Dictus meeting {instance}")));
        }
        let mut tap: AudioObjectID = 0;
        // SAFETY: `create_tap` is AudioHardwareCreateProcessTap, called with a live description
        // and a valid out pointer.
        let status = unsafe { create_tap(Retained::as_ptr(&description), &mut tap) };
        if status != 0 {
            return Err(format!(
                "cannot create the system audio tap (OSStatus {status}). Check System Settings, \
                 Privacy & Security, Screen & System Audio Recording"
            ));
        }

        let name = format!("Dictus meeting tap {instance}");
        // SAFETY: a live description.
        let tap_uid = unsafe { description.UUID().UUIDString() };
        let sub_tap = CFDictionary::<CFString, CFType>::from_slices(
            &[
                &*key(kAudioSubTapUIDKey),
                &*key(kAudioSubTapDriftCompensationKey),
            ],
            &[
                as_cf_string(&tap_uid).as_ref(),
                CFBoolean::new(true).as_ref(),
            ],
        );
        let taps = CFArray::from_retained_objects(&[sub_tap]);
        let (cf_name, cf_uid) = (
            CFString::from_str(&name),
            CFString::from_str(&format!("com.dictus.meeting.tap.{instance}")),
        );
        let aggregate_properties = CFDictionary::<CFString, CFType>::from_slices(
            &[
                &*key(kAudioAggregateDeviceNameKey),
                &*key(kAudioAggregateDeviceUIDKey),
                &*key(kAudioAggregateDeviceTapListKey),
                &*key(kAudioAggregateDeviceTapAutoStartKey),
                &*key(kAudioEndPointDeviceIsPrivateKey),
            ],
            &[
                cf_name.as_ref(),
                cf_uid.as_ref(),
                taps.as_ref(),
                CFBoolean::new(true).as_ref(),
                CFBoolean::new(true).as_ref(),
            ],
        );
        let mut aggregate: AudioObjectID = 0;
        // SAFETY: a valid dictionary and out pointer.
        let status = unsafe {
            AudioHardwareCreateAggregateDevice(
                aggregate_properties.as_opaque(),
                NonNull::from(&mut aggregate),
            )
        };
        if status != 0 {
            // SAFETY: `tap` was created above and is not used elsewhere.
            unsafe { destroy_tap(tap) };
            return Err(format!(
                "cannot create the system audio device (OSStatus {status})"
            ));
        }
        Ok(Self {
            tap,
            aggregate,
            name,
            output_name,
            destroy_tap,
        })
    }

    /// The name cpal lists the tap's aggregate device under.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The output device being recorded.
    pub fn output_name(&self) -> &str {
        &self.output_name
    }
}

impl Drop for Tap {
    fn drop(&mut self) {
        // SAFETY: both objects were created by this Tap and are destroyed once.
        unsafe {
            AudioHardwareDestroyAggregateDevice(self.aggregate);
            (self.destroy_tap)(self.tap);
        }
    }
}

fn symbol<T: Copy>(name: &CStr) -> Option<T> {
    // SAFETY: dlsym with RTLD_DEFAULT and a valid C string.
    let found = unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) };
    // SAFETY: callers name a C function whose signature is `T`, a function pointer type.
    (!found.is_null()).then(|| unsafe { std::mem::transmute_copy::<*mut c_void, T>(&found) })
}

fn property<T: Copy>(
    object: AudioObjectID,
    selector: AudioObjectPropertySelector,
) -> Result<T, String> {
    let address = AudioObjectPropertyAddress {
        mSelector: selector,
        mScope: kAudioObjectPropertyScopeGlobal,
        mElement: kAudioObjectPropertyElementMain,
    };
    let mut value = std::mem::MaybeUninit::<T>::uninit();
    let mut size = std::mem::size_of::<T>() as u32;
    // SAFETY: `value` has room for `size` bytes, and the selectors used here return a `T`.
    let status = unsafe {
        AudioObjectGetPropertyData(
            object,
            NonNull::from(&address),
            0,
            std::ptr::null(),
            NonNull::from(&mut size),
            NonNull::from(&mut value).cast(),
        )
    };
    if status != 0 {
        return Err(format!(
            "cannot read audio property {selector:#x} (OSStatus {status})"
        ));
    }
    // SAFETY: the call succeeded and filled `value`.
    Ok(unsafe { value.assume_init() })
}

/// A property that returns a retained CFString.
fn cf_string_property(
    object: AudioObjectID,
    selector: AudioObjectPropertySelector,
) -> Result<CFRetained<CFString>, String> {
    let raw: *mut CFString = property(object, selector)?;
    // SAFETY: Core Audio returns these strings retained, and the caller now owns them.
    NonNull::new(raw)
        .map(|p| unsafe { CFRetained::from_raw(p) })
        .ok_or_else(|| format!("audio property {selector:#x} is empty"))
}

fn key(name: &CStr) -> CFRetained<CFString> {
    CFString::from_str(name.to_str().unwrap_or_default())
}

/// CFString and NSString are toll-free bridged: the same object under two types.
fn as_ns_string(s: &CFString) -> &NSString {
    // SAFETY: toll-free bridging.
    unsafe { &*(s as *const CFString as *const NSString) }
}

fn as_cf_string(s: &NSString) -> &CFString {
    // SAFETY: toll-free bridging.
    unsafe { &*(s as *const NSString as *const CFString) }
}
