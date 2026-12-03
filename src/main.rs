//! SigmaOS-kernel-install — install kernel images into a boot dir.
//!
//! Usage:
//!   sigmaos-kernel-install list --boot-dir <dir>
//!   sigmaos-kernel-install add --boot-dir <dir> --release <rel>
//!       --image <vmlinuz> [--initramfs <img>] [--bootloader <bl>]
//!       [--keep <n>] [--args "<cmdline>"] [--apply]
//!
//! `add` prints the install plan (files copied, stale kernels pruned,
//! bootloader entry) and, with `--apply`, performs the copies and
//! stale removals inside --boot-dir. Boot entries are printed for
//! manual placement (they live outside the boot dir).

use sigmaos_kernel_install as ki;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "usage: sigmaos-kernel-install <list|add> [options]";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("sigmaos-kernel-install: {e}");
            ExitCode::FAILURE
        }
    }
}

fn opt(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn has(args: &[String], name: &str) -> bool {
    args.iter().any(|a| a == name)
}

/// Scan boot_dir for `vmlinuz-<release>` files, pairing
/// `initramfs-<release>.img` companions.
fn scan_boot_dir(boot_dir: &Path) -> Result<Vec<ki::KernelImage>, String> {
    let mut images = Vec::new();
    let rd =
        std::fs::read_dir(boot_dir).map_err(|e| format!("read {}: {e}", boot_dir.display()))?;
    for ent in rd.flatten() {
        let name = ent.file_name().to_string_lossy().into_owned();
        let Some(rel) = name.strip_prefix("vmlinuz-") else {
            continue;
        };
        if rel.is_empty() || rel.contains('/') {
            continue;
        }
        let ir = boot_dir.join(format!("initramfs-{rel}.img"));
        images.push(ki::KernelImage {
            release: rel.to_string(),
            image: ent.path(),
            initramfs: ir.is_file().then_some(ir),
        });
    }
    images.sort_by(|a, b| a.release.cmp(&b.release));
    Ok(images)
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or("");
    let rest = &args[1.min(args.len())..];

    let boot_dir = opt(rest, "--boot-dir")
        .map(PathBuf::from)
        .ok_or_else(|| format!("{USAGE}\n(missing --boot-dir)"))?;

    match cmd {
        "list" => {
            let installed = ki::discover_installed(&boot_dir, &scan_boot_dir(&boot_dir)?);
            if installed.is_empty() {
                println!("no kernels installed in {}", boot_dir.display());
            }
            for k in &installed {
                println!("{}", k.release);
                for f in &k.files {
                    println!("    {}", f.display());
                }
            }
            Ok(())
        }
        "add" => {
            let release = opt(rest, "--release").ok_or("add: missing --release")?;
            let image = opt(rest, "--image")
                .map(PathBuf::from)
                .ok_or("add: missing --image")?;
            let initramfs = opt(rest, "--initramfs").map(PathBuf::from);
            let bootloader =
                ki::Bootloader::parse(&opt(rest, "--bootloader").unwrap_or_else(|| "grub".into()))
                    .map_err(|e| e.to_string())?;
            let keep: usize = opt(rest, "--keep")
                .unwrap_or_else(|| "3".into())
                .parse()
                .map_err(|_| "--keep must be a positive integer".to_string())?;
            let kargs = opt(rest, "--args").unwrap_or_default();
            let apply = has(rest, "--apply");

            let new_kernel = ki::KernelImage {
                release,
                image,
                initramfs,
            };
            let installed = ki::discover_installed(&boot_dir, &scan_boot_dir(&boot_dir)?);
            let plan =
                ki::plan_install(&boot_dir, &new_kernel, &installed, bootloader, keep, &kargs)
                    .map_err(|e| e.to_string())?;

            println!("install plan for {}", new_kernel.release);
            for f in &plan.files {
                println!("  copy {} -> {}", f.source.display(), f.dest.display());
            }
            for s in &plan.stale {
                println!("  prune {}", s.release);
                for f in &s.files {
                    println!("    rm {}", f.display());
                }
            }
            println!("\nbootloader entry:\n{}", plan.boot_entry);

            if apply {
                for f in &plan.files {
                    std::fs::copy(&f.source, &f.dest)
                        .map_err(|e| format!("copy {}: {e}", f.source.display()))?;
                }
                for s in &plan.stale {
                    for f in &s.files {
                        match std::fs::remove_file(f) {
                            Ok(()) => {}
                            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                            Err(e) => return Err(format!("rm {}: {e}", f.display())),
                        }
                    }
                }
                eprintln!("applied: files installed, stale kernels pruned");
            } else {
                eprintln!("dry run — pass --apply to install");
            }
            Ok(())
        }
        _ => Err(USAGE.into()),
    }
}
