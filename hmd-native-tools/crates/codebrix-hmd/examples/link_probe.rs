//! The LINK PROBE: a program that links the whole VR runtime as an executable, so the build's
//! gate checks what the real code needs from the system a second way, beside the shipped
//! library itself (which reaches the runtime through its sessions).
//!
//! Why it exists: a shared library's NEEDED entries and glibc symbol versions show only what its
//! exported functions reach. The probe references the runtime's headset loop directly (and
//! through it the display, wgpu with its Vulkan backend, tracking, the cameras and the
//! controllers) from a program, so its NEEDED entries and glibc versions are those of the real
//! code whatever the library exports. It is how the runtime's use of glibc's gettid(), which
//! needs glibc 2.30, was found.
//! `linux/container-build.sh` builds it next to the library (same container, same toolchain,
//! network off) and `linux/container-gate.sh` holds it to the same rules: system libraries
//! only, glibc no newer than the floor.
//!
//! It is never shipped. Run with no argument it only prints this purpose and the library's
//! build information; `--run-headset [--profile FILE]` really starts an (empty) VR session on
//! the headset the profile describes (without `--profile`: the profile named by
//! CODEBRIX_HMD_PROFILE, else the user's own; with none, it refuses and says how to give one).

use codebrix_hmd_session::codebrix_hmd_profile;
use codebrix_hmd_session::codebrix_hmd_runtime::settings::Settings;
use codebrix_hmd_session::codebrix_hmd_runtime::{App, Control, EyeTargets, EyeView, FrameInput, Gpu, RuntimeArgs, run_headset, wgpu};

/// An application that shows nothing (the runtime draws its own prompts and controllers).
struct EmptyApp;

impl App for EmptyApp {
    fn init_gpu(&mut self, _gpu: &Gpu<'_>) {}

    fn update(&mut self, _input: &FrameInput, _control: &mut Control) {}

    fn render(&mut self, gpu: &Gpu<'_>, _targets: EyeTargets<'_>, _views: &[EyeView; 2]) -> wgpu::CommandBuffer {
        gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("link probe") }).finish()
    }
}

fn main() {
    let mut buf = [0u8; 512];
    let mut len = 0u32;
    // SAFETY: a writable buffer of its length and a writable length.
    unsafe { codebrix_hmd::cbhmd_build_info(buf.as_mut_ptr(), buf.len() as u32, &mut len) };
    let info = String::from_utf8_lossy(&buf[..len as usize]);
    println!("libcodebrix_hmd ABI {}: {info}", codebrix_hmd::cbhmd_abi_version());
    if std::env::args().nth(1).as_deref() != Some("--run-headset") {
        println!("link probe: links the whole VR runtime so the build's gate can check its system needs;");
        println!("`link_probe --run-headset` starts an empty VR session on the headset.");
        return;
    }
    let mut args = RuntimeArgs::from_settings(&Settings::default());
    let rest: Vec<String> = std::env::args().skip(2).collect();
    if let [flag, file] = rest.as_slice()
        && flag == "--profile"
    {
        args.profile = Some(file.into());
    }
    let profile = match codebrix_hmd_profile::locate::require(args.profile.as_deref()) {
        Ok((profile, _)) => profile,
        Err(error) => {
            eprintln!("link probe: {error}");
            std::process::exit(1);
        }
    };
    if let Err(error) = run_headset(&mut EmptyApp, &args, Control::new(1.6), profile) {
        eprintln!("link probe: {error}");
        std::process::exit(1);
    }
}
