# SigmaOS-kernel-install

Kernel image installer for SigmaOS — stages `vmlinuz`/`initramfs` pairs
into a boot directory, prunes stale kernels, and emits bootloader-entry
descriptions (entries themselves are printed for manual placement since
they live outside the boot dir).

- **Category:** Boot
- **Language:** Rust
- **Provides:** `kernel`, `initramfs`, `boot`

## CLI

```
sigmaos-kernel-install list --boot-dir <dir>

sigmaos-kernel-install add --boot-dir <dir> --release <rel>
    --image <vmlinuz> [--initramfs <img>] [--bootloader <bl>]
    [--keep <n>] [--args "<cmdline>"] [--apply]
```

`add` always prints the install plan first (files copied, stale kernels
pruned, bootloader entry); file operations and stale removals only run
with `--apply`. `--bootloader` accepts the `Bootloader` enum values via
`Bootloader::parse`.

## Library

- `KernelImage`, `BootFile`, `InstalledKernel` models
- `InstallPlan` — computed plan (copies + prunes + entry)
- `KernelImage::validate_release` — release-name validation
- `InstallError` — fail-fast error enum

## Build & Test

```sh
cargo build
cargo test
cargo clippy -- -D warnings
cargo fmt --check
```

Part of the SigmaOS multi-repository component ecosystem.

## What's next

- Harden edge cases, extend differential tests against the reference behavior, and wire the component into the ISO image / dependent suites.
- Agent entry points: `AGENTS.md` (rules), `STATUS.md` (current state + fleet connections), `COMPONENT.toml` (contract), `wiki/` (full docs).

## See Also

- [SigmaOS-bootctl](https://github.com/AaryanSinghChauhan09/SigmaOS-bootctl) — boot entry registry
- [SigmaOS-kernel](https://github.com/AaryanSinghChauhan09/SigmaOS-kernel) — Kernel interface for SigmaOS userspace — read-only inspection: release/version, boot cmdline, loaded modules, sysctl params, feature probes (namespaces, cgroups, eBPF, io_uring, LSM)
- [SigmaOS-ISO](https://github.com/AaryanSinghChauhan09/SigmaOS-ISO) — bootable images + installers
