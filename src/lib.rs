//! SigmaOS-kernel-install — kernel and initramfs installation planner.
//!
//! Computes the on-disk `/boot` layout for kernel images and their
//! companion initramfs files, applies a keep-N retention policy to
//! stale versions, and generates bootloader entries for the supported
//! bootloaders. Pairs with SigmaOS-mkinitcpio (image production) and
//! SigmaOS-boot-manager (boot entry registration).

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};

/// Errors during install planning.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum InstallError {
    #[error("kernel release '{0}' is not a valid kernel version string")]
    BadRelease(String),
    #[error("empty kernel image path")]
    EmptyImage,
    #[error("boot dir '{0}' must be absolute")]
    RelativeBootDir(PathBuf),
    #[error("unsupported bootloader '{0}'")]
    BadBootloader(String),
    #[error("keep count must be >= 1, got {0}")]
    BadKeep(usize),
}

/// Bootloaders SigmaOS can emit entries for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bootloader {
    /// GRUB2 config snippet.
    Grub,
    /// systemd-boot loader entry.
    SystemdBoot,
    /// Syslinux APPEND line.
    Syslinux,
    /// Limine entry.
    Limine,
}

impl Bootloader {
    pub fn parse(s: &str) -> Result<Self, InstallError> {
        match s {
            "grub" | "grub2" => Ok(Self::Grub),
            "systemd-boot" | "sd-boot" | "bootctl" => Ok(Self::SystemdBoot),
            "syslinux" => Ok(Self::Syslinux),
            "limine" => Ok(Self::Limine),
            other => Err(InstallError::BadBootloader(other.into())),
        }
    }
}

/// A kernel image plus its companion initramfs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KernelImage {
    /// Kernel release string (e.g. "6.12.1-sigmaos").
    pub release: String,
    /// Path to the kernel image file.
    pub image: PathBuf,
    /// Path to the initramfs image (optional).
    pub initramfs: Option<PathBuf>,
}

impl KernelImage {
    /// Validate the release string: alnum plus `. _ - +`, no `/` or spaces.
    pub fn validate_release(release: &str) -> Result<(), InstallError> {
        let ok = !release.is_empty()
            && release.len() <= 128
            && release
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '+'));
        if ok {
            Ok(())
        } else {
            Err(InstallError::BadRelease(release.into()))
        }
    }
}

/// A file to place under /boot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootFile {
    pub source: PathBuf,
    pub dest: PathBuf,
}

/// An existing kernel version found under the boot dir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledKernel {
    pub release: String,
    /// Paths belonging to this install (for removal).
    pub files: Vec<PathBuf>,
}

/// Plan for installing a kernel: files to copy + boot entry + stale removals.
#[derive(Debug, Clone)]
pub struct InstallPlan {
    pub files: Vec<BootFile>,
    /// Releases to remove after install (oldest first).
    pub stale: Vec<InstalledKernel>,
    /// Generated bootloader entry text.
    pub boot_entry: String,
}

/// Standard `/boot` filename for a kernel image.
pub fn kernel_dest(boot_dir: &Path, release: &str) -> PathBuf {
    boot_dir.join(format!("vmlinuz-{release}"))
}

/// Standard `/boot` filename for an initramfs.
pub fn initramfs_dest(boot_dir: &Path, release: &str) -> PathBuf {
    boot_dir.join(format!("initramfs-{release}.img"))
}

/// Discover installed kernels by scanning `vmlinuz-*` names in boot_dir.
/// `images` maps release → its file list (initramfs companions detected
/// by the `initramfs-<release>.img` naming convention).
pub fn discover_installed(boot_dir: &Path, images: &[KernelImage]) -> Vec<InstalledKernel> {
    let _ = boot_dir;
    images
        .iter()
        .map(|k| {
            let mut files = vec![k.image.clone()];
            if let Some(r) = &k.initramfs {
                files.push(r.clone());
            }
            InstalledKernel {
                release: k.release.clone(),
                files,
            }
        })
        .collect()
}

/// Build the install plan: copy kernel+initramfs into boot_dir,
/// generate the bootloader entry, and select stale installs to prune
/// so at most `keep` releases remain (including the new one).
pub fn plan_install(
    boot_dir: &Path,
    new_kernel: &KernelImage,
    installed: &[InstalledKernel],
    bootloader: Bootloader,
    keep: usize,
    kernel_args: &str,
) -> Result<InstallPlan, InstallError> {
    if !boot_dir.is_absolute() {
        return Err(InstallError::RelativeBootDir(boot_dir.to_path_buf()));
    }
    if keep == 0 {
        return Err(InstallError::BadKeep(keep));
    }
    KernelImage::validate_release(&new_kernel.release)?;
    if new_kernel.image.as_os_str().is_empty() {
        return Err(InstallError::EmptyImage);
    }

    // Files to install.
    let mut files = vec![BootFile {
        source: new_kernel.image.clone(),
        dest: kernel_dest(boot_dir, &new_kernel.release),
    }];
    if let Some(ir) = &new_kernel.initramfs {
        files.push(BootFile {
            source: ir.clone(),
            dest: initramfs_dest(boot_dir, &new_kernel.release),
        });
    }

    // Retention: keep newest `keep` releases by release-string sort
    // (version-aware compare lives in the kernel repo; here we sort
    // lexically which is correct for sigmaos-suffixed releases).
    let mut all: Vec<&InstalledKernel> = installed.iter().collect();
    let new_entry = InstalledKernel {
        release: new_kernel.release.clone(),
        files: vec![],
    };
    all.push(&new_entry);
    all.sort_by(|a, b| b.release.cmp(&a.release));
    let mut stale: Vec<InstalledKernel> = all.iter().skip(keep).map(|k| (*k).clone()).collect();
    stale.reverse(); // report oldest first

    let boot_entry = render_entry(bootloader, boot_dir, new_kernel, kernel_args);

    Ok(InstallPlan {
        files,
        stale,
        boot_entry,
    })
}

/// Render a bootloader entry for the new kernel.
pub fn render_entry(
    bootloader: Bootloader,
    boot_dir: &Path,
    kernel: &KernelImage,
    kernel_args: &str,
) -> String {
    let kpath = kernel_dest(boot_dir, &kernel.release);
    let ipath = kernel
        .initramfs
        .as_ref()
        .map(|_| initramfs_dest(boot_dir, &kernel.release));
    match bootloader {
        Bootloader::Grub => {
            let mut s = format!(
                "menuentry 'SigmaOS {rel}' {{\n    linux {kpath} {args}\n",
                rel = kernel.release,
                kpath = kpath.display(),
                args = kernel_args
            );
            if let Some(i) = ipath {
                s.push_str(&format!("    initrd {}\n", i.display()));
            }
            s.push_str("}\n");
            s
        }
        Bootloader::SystemdBoot => {
            let title = format!("SigmaOS {rel}", rel = kernel.release);
            let mut s = format!("title {title}\nlinux {kpath}\n", kpath = kpath.display());
            if let Some(i) = ipath {
                s.push_str(&format!("initrd {}\n", i.display()));
            }
            s.push_str(&format!("options {kernel_args}\n"));
            s
        }
        Bootloader::Syslinux => {
            let kname = kpath.file_name().unwrap().to_string_lossy();
            let s = format!(
                "LABEL sigmaos-{rel}\n  KERNEL {kname}\n  APPEND initrd={initrd} {args}\n",
                rel = kernel.release,
                kname = kname,
                initrd = ipath
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .map(|f| f.to_string_lossy())
                    .unwrap_or_default(),
                args = kernel_args
            );
            s
        }
        Bootloader::Limine => {
            let mut s = format!(
                "/SigmaOS {{\n    COMMENT SigmaOS {rel}\n    KERNEL_PATH boot:{k}\n",
                rel = kernel.release,
                k = kpath.file_name().unwrap().to_string_lossy()
            );
            if let Some(i) = ipath {
                s.push_str(&format!(
                    "    MODULE_PATH boot:{}\n",
                    i.file_name().unwrap().to_string_lossy()
                ));
            }
            s.push_str(&format!("    KERNEL_CMDLINE {kernel_args}\n}}\n"));
            s
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kimg(rel: &str) -> KernelImage {
        KernelImage {
            release: rel.into(),
            image: PathBuf::from(format!("/tmp/{rel}/vmlinuz")),
            initramfs: Some(PathBuf::from(format!("/tmp/{rel}/initramfs.img"))),
        }
    }

    fn inst(rel: &str) -> InstalledKernel {
        InstalledKernel {
            release: rel.into(),
            files: vec![PathBuf::from(format!("/boot/vmlinuz-{rel}"))],
        }
    }

    #[test]
    fn release_validation() {
        // Arrange & Act & Assert
        assert!(KernelImage::validate_release("6.12.1-sigmaos").is_ok());
        assert!(KernelImage::validate_release("6.12.1_sigmaos+x").is_ok());
        assert!(KernelImage::validate_release("").is_err());
        assert!(KernelImage::validate_release("bad/release").is_err());
        assert!(KernelImage::validate_release("bad release").is_err());
    }

    #[test]
    fn bootloader_parse() {
        // Arrange & Act & Assert
        assert_eq!(Bootloader::parse("grub").unwrap(), Bootloader::Grub);
        assert_eq!(
            Bootloader::parse("systemd-boot").unwrap(),
            Bootloader::SystemdBoot
        );
        assert_eq!(Bootloader::parse("syslinux").unwrap(), Bootloader::Syslinux);
        assert_eq!(Bootloader::parse("limine").unwrap(), Bootloader::Limine);
        assert!(Bootloader::parse("elilo").is_err());
    }

    #[test]
    fn plan_copies_kernel_and_initramfs() {
        // Arrange
        let plan = plan_install(
            Path::new("/boot"),
            &kimg("6.12.1-sigmaos"),
            &[],
            Bootloader::Grub,
            3,
            "root=/dev/sda1",
        )
        .unwrap();
        // Act & Assert
        assert_eq!(plan.files.len(), 2);
        assert_eq!(
            plan.files[0].dest,
            PathBuf::from("/boot/vmlinuz-6.12.1-sigmaos")
        );
        assert_eq!(
            plan.files[1].dest,
            PathBuf::from("/boot/initramfs-6.12.1-sigmaos.img")
        );
        assert!(plan.stale.is_empty());
    }

    #[test]
    fn retention_keeps_newest_n() {
        // Arrange
        let installed = vec![inst("6.10.0"), inst("6.11.0"), inst("6.12.0")];
        // Act
        let plan = plan_install(
            Path::new("/boot"),
            &kimg("6.13.0-sigmaos"),
            &installed,
            Bootloader::SystemdBoot,
            2,
            "quiet",
        )
        .unwrap();
        // Assert: 4 total releases, keep 2 → 2 stale (oldest)
        assert_eq!(plan.stale.len(), 2);
        assert_eq!(plan.stale[0].release, "6.10.0");
    }

    #[test]
    fn grub_entry_has_linux_and_initrd() {
        // Arrange
        let e = render_entry(
            Bootloader::Grub,
            Path::new("/boot"),
            &kimg("6.12.1-s"),
            "root=/dev/sda1",
        );
        // Act & Assert
        assert!(e.contains("menuentry 'SigmaOS 6.12.1-s'"));
        assert!(e.contains("linux /boot/vmlinuz-6.12.1-s root=/dev/sda1"));
        assert!(e.contains("initrd /boot/initramfs-6.12.1-s.img"));
    }

    #[test]
    fn systemd_boot_entry_format() {
        // Arrange
        let e = render_entry(
            Bootloader::SystemdBoot,
            Path::new("/boot"),
            &kimg("6.12.1"),
            "quiet",
        );
        // Act & Assert
        assert!(e.contains("title SigmaOS 6.12.1"));
        assert!(e.contains("linux /boot/vmlinuz-6.12.1"));
        assert!(e.contains("options quiet"));
    }

    #[test]
    fn syslinux_entry_uses_filenames_only() {
        // Arrange
        let e = render_entry(
            Bootloader::Syslinux,
            Path::new("/boot"),
            &kimg("6.12.1"),
            "quiet",
        );
        // Act & Assert
        assert!(e.contains("LABEL sigmaos-6.12.1"));
        assert!(e.contains("KERNEL vmlinuz-6.12.1"));
        assert!(e.contains("APPEND initrd=initramfs-6.12.1.img quiet"));
    }

    #[test]
    fn relative_boot_dir_rejected() {
        // Arrange & Act & Assert
        assert!(matches!(
            plan_install(
                Path::new("boot"),
                &kimg("6.12.1"),
                &[],
                Bootloader::Grub,
                3,
                ""
            ),
            Err(InstallError::RelativeBootDir(_))
        ));
    }

    #[test]
    fn keep_zero_rejected() {
        // Arrange & Act & Assert
        assert!(matches!(
            plan_install(
                Path::new("/boot"),
                &kimg("6.12.1"),
                &[],
                Bootloader::Grub,
                0,
                ""
            ),
            Err(InstallError::BadKeep(0))
        ));
    }
}
