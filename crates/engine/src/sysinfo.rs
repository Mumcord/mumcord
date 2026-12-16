//! System details for crash reports and diagnostics (#568): OS, kernel, desktop, CPU with its
//! instruction sets, graphics cards with driver versions and memory. Read from files and a few
//! `--version` style tools; nothing personal (no host name, user name or serial numbers).

#[cfg(target_os = "linux")]
use std::process::Command;
#[cfg(target_os = "linux")]
use std::time::Duration;

/// One line per fact, e.g. `cpu: …`. Missing facts are left out.
pub fn collect() -> Vec<String> {
    let mut lines = Vec::new();
    let mut push = |key: &str, value: Option<String>| {
        if let Some(value) = value.filter(|v| !v.trim().is_empty()) {
            lines.push(format!("{key}: {}", value.trim()));
        }
    };
    push("os", os_name());
    push("kernel", kernel());
    push("desktop", desktop());
    push("cpu", cpu_model());
    push("instruction sets", Some(instruction_sets().join(" ")));
    for (i, gpu) in gpus().into_iter().enumerate() {
        push(&format!("gpu {}", i + 1), Some(gpu));
    }
    push("opengl", opengl());
    push("memory", memory());
    lines
}

/// The x86 or ARM instruction set extensions this CPU has, as the program sees them.
pub fn instruction_sets() -> Vec<&'static str> {
    #[allow(unused_mut)]
    let mut found: Vec<&'static str> = Vec::new();
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        macro_rules! check {
            ($($feature:tt),*) => {
                $(if std::arch::is_x86_feature_detected!($feature) { found.push($feature); })*
            };
        }
        check!(
            "sse2",
            "sse3",
            "ssse3",
            "sse4.1",
            "sse4.2",
            "popcnt",
            "aes",
            "pclmulqdq",
            "avx",
            "f16c",
            "fma",
            "bmi1",
            "bmi2",
            "avx2",
            "avx512f",
            "avx512bw",
            "avx512vl",
            "sha"
        );
    }
    #[cfg(target_arch = "aarch64")]
    {
        macro_rules! check {
            ($($feature:tt),*) => {
                $(if std::arch::is_aarch64_feature_detected!($feature) { found.push($feature); })*
            };
        }
        check!("neon", "aes", "sha2", "crc", "dotprod", "sve");
    }
    found
}

/// Runs a version tool briefly; `None` when it is missing, fails or takes too long.
#[cfg(target_os = "linux")]
fn tool(program: &str, args: &[&str]) -> Option<String> {
    let mut child = Command::new(program)
        .args(args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    for _ in 0..30 {
        if let Some(status) = child.try_wait().ok()? {
            if !status.success() {
                return None;
            }
            let mut out = String::new();
            std::io::Read::read_to_string(&mut child.stdout.take()?, &mut out).ok()?;
            return Some(out);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = child.kill();
    None
}

#[cfg(target_os = "linux")]
fn read(path: &str) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

#[cfg(target_os = "linux")]
fn os_name() -> Option<String> {
    let release = os_release_text()?;
    let field = |name: &str| {
        release.lines().find_map(|l| {
            l.strip_prefix(&format!("{name}="))
                .map(|v| v.trim_matches('"').to_owned())
        })
    };
    let pretty = field("PRETTY_NAME").or_else(|| field("NAME"))?;
    Some(match field("VERSION_ID") {
        Some(version) if !pretty.contains(&version) => format!("{pretty} ({version})"),
        _ => pretty,
    })
}

#[cfg(target_os = "linux")]
fn os_release_text() -> Option<String> {
    read("/etc/os-release").or_else(|| read("/usr/lib/os-release"))
}

#[cfg(not(target_os = "linux"))]
fn os_name() -> Option<String> {
    Some(crate::diag::os_description())
}

#[cfg(target_os = "linux")]
fn kernel() -> Option<String> {
    read("/proc/sys/kernel/osrelease")
}

#[cfg(not(target_os = "linux"))]
fn kernel() -> Option<String> {
    None
}

#[cfg(target_os = "linux")]
fn desktop() -> Option<String> {
    let var = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    let name = var("XDG_CURRENT_DESKTOP").unwrap_or_else(|| "unknown".to_owned());
    let session = var("XDG_SESSION_TYPE").unwrap_or_else(|| {
        if var("WAYLAND_DISPLAY").is_some() {
            "wayland".to_owned()
        } else if var("DISPLAY").is_some() {
            "x11".to_owned()
        } else {
            "unknown".to_owned()
        }
    });
    let lower = name.to_ascii_lowercase();
    let version = if lower.contains("gnome") {
        tool("gnome-shell", &["--version"])
    } else if lower.contains("kde") {
        tool("plasmashell", &["--version"])
    } else if lower.contains("xfce") {
        tool("xfce4-session", &["--version"]).and_then(|v| v.lines().next().map(str::to_owned))
    } else {
        None
    };
    let compositor = if session == "wayland" {
        var("WAYLAND_DISPLAY").map(|d| format!(", display {d}"))
    } else {
        None
    };
    Some(format!(
        "{name} on {session}{}{}",
        version
            .map(|v| format!(", {}", v.trim()))
            .unwrap_or_default(),
        compositor.unwrap_or_default()
    ))
}

#[cfg(not(target_os = "linux"))]
fn desktop() -> Option<String> {
    None
}

#[cfg(target_os = "linux")]
fn cpu_model() -> Option<String> {
    let info = read("/proc/cpuinfo")?;
    let model = cpu_name_in(&info)?;
    let threads = info.lines().filter(|l| l.starts_with("processor")).count();
    Some(format!("{model}, {threads} threads"))
}

#[cfg(target_os = "linux")]
fn cpu_name_in(cpuinfo: &str) -> Option<String> {
    cpuinfo
        .lines()
        .find_map(|l| l.strip_prefix("model name").and_then(|r| r.split_once(':')))
        .map(|(_, v)| v.trim().to_owned())
}

#[cfg(not(target_os = "linux"))]
fn cpu_model() -> Option<String> {
    std::thread::available_parallelism()
        .ok()
        .map(|n| format!("{} threads ({})", n, std::env::consts::ARCH))
}

/// Every DRM card: PCI ids, name from `lspci` when available, the kernel driver and its
/// version (the NVIDIA driver reports its own).
#[cfg(target_os = "linux")]
fn gpus() -> Vec<String> {
    drm_cards()
        .into_iter()
        .map(
            |DrmCard {
                 card,
                 vendor,
                 product,
             }| {
                let device = format!("/sys/class/drm/{card}/device");
                let driver = std::fs::read_link(format!("{device}/driver"))
                    .ok()
                    .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()));
                let name = lspci_name(&vendor, &product)
                    .map(|(vendor, device)| format!("{vendor} {device}"));
                let version = match driver.as_deref() {
                    Some("nvidia") => read("/proc/driver/nvidia/version")
                        .and_then(|v| v.lines().next().map(str::to_owned)),
                    Some(module) => read(&format!("/sys/module/{module}/version")),
                    None => None,
                };
                format!(
                    "{} [{vendor}:{product}], driver {}{}",
                    name.unwrap_or_else(|| "unknown".to_owned()),
                    driver.unwrap_or_else(|| "none".to_owned()),
                    version
                        .map(|v| format!(" {}", v.trim()))
                        .unwrap_or_default()
                )
            },
        )
        .collect()
}

#[cfg(not(target_os = "linux"))]
fn gpus() -> Vec<String> {
    Vec::new()
}

/// A DRM card and its PCI ids (without `0x`).
#[cfg(target_os = "linux")]
struct DrmCard {
    card: String,
    vendor: String,
    product: String,
}

#[cfg(target_os = "linux")]
fn drm_cards() -> Vec<DrmCard> {
    let Ok(entries) = std::fs::read_dir("/sys/class/drm") else {
        return Vec::new();
    };
    let mut cards: Vec<_> = entries
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("card") && !n.contains('-'))
        .collect();
    cards.sort();
    cards
        .into_iter()
        .filter_map(|card| {
            let id = |f: &str| {
                read(&format!("/sys/class/drm/{card}/device/{f}"))
                    .map(|v| v.trim().trim_start_matches("0x").to_owned())
            };
            Some(DrmCard {
                vendor: id("vendor")?,
                product: id("device")?,
                card,
            })
        })
        .collect()
}

/// Vendor and device name of a PCI device from `lspci`, e.g. `("NVIDIA Corporation",
/// "AD104 [GeForce RTX 4070 Ti]")`.
#[cfg(target_os = "linux")]
fn lspci_name(vendor: &str, product: &str) -> Option<(String, String)> {
    let out = tool("lspci", &["-mm", "-d", &format!("{vendor}:{product}")])?;
    let line = out.lines().next()?.to_owned();
    let fields: Vec<&str> = line.split('"').filter(|f| !f.trim().is_empty()).collect();
    Some(((*fields.get(2)?).to_owned(), (*fields.get(3)?).to_owned()))
}

/// What the usage measurements of "Help improve Mumcord" (issue #908) need about this
/// machine, unprocessed: the report keeps only families, cleaned model names and rounded
/// memory. Reading it may run `lspci`; call it off the UI and audio threads.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Hardware {
    /// Processor model as the system names it.
    pub cpu: Option<String>,
    /// Graphics card models, e.g. "NVIDIA GeForce RTX 4070 Ti".
    pub gpus: Vec<String>,
    pub ram_bytes: Option<u64>,
    /// Short OS version: the kernel's major.minor on Linux, e.g. "6.17"; "10" or "11" on
    /// Windows; the product version on macOS, e.g. "15.1"; the release on FreeBSD, e.g. "15.1".
    pub os_version: Option<String>,
    /// The distribution on Linux ("Ubuntu 24.04") or the edition on Windows ("Windows 11
    /// Pro"); uncleaned.
    pub os_distro: Option<String>,
}

#[cfg(target_os = "linux")]
pub fn hardware() -> Hardware {
    Hardware {
        cpu: read("/proc/cpuinfo").and_then(|info| cpu_name_in(&info)),
        gpus: drm_cards()
            .iter()
            .filter_map(|card| lspci_name(&card.vendor, &card.product))
            .map(|(vendor, device)| gpu_model_name(&vendor, &device))
            .collect(),
        ram_bytes: read("/proc/meminfo").and_then(|info| {
            info.lines()
                .find_map(|l| l.strip_prefix("MemTotal:"))
                .and_then(|r| r.split_whitespace().next()?.parse::<u64>().ok())
                .map(|kib| kib * 1024)
        }),
        os_version: kernel().and_then(|k| short_kernel_version(&k)),
        os_distro: os_release_text().and_then(|text| linux_distro(&text)),
    }
}

#[cfg(target_os = "macos")]
pub fn hardware() -> Hardware {
    Hardware {
        cpu: macos::sysctl_string(c"machdep.cpu.brand_string"),
        gpus: Vec::new(),
        ram_bytes: macos::sysctl_u64(c"hw.memsize"),
        os_version: macos::sysctl_string(c"kern.osproductversion"),
        os_distro: None,
    }
}

#[cfg(windows)]
pub fn hardware() -> Hardware {
    windows::hardware()
}

/// Only the release ("15.1-RELEASE-p2" → "15.1"); FreeBSD has no distribution or edition.
#[cfg(target_os = "freebsd")]
pub fn hardware() -> Hardware {
    Hardware {
        os_version: crate::diag::os_release().and_then(|r| short_kernel_version(&r)),
        ..Hardware::default()
    }
}

#[cfg(not(any(
    target_os = "linux",
    target_os = "macos",
    target_os = "freebsd",
    windows
)))]
pub fn hardware() -> Hardware {
    Hardware::default()
}

/// "6.17.5-arch1-1" → "6.17"; FreeBSD's "15.1-RELEASE-p2" → "15.1".
#[cfg(any(target_os = "linux", target_os = "freebsd", test))]
fn short_kernel_version(release: &str) -> Option<String> {
    let mut parts = release.trim().split(['.', '-']);
    let major = parts.next().filter(|p| p.parse::<u32>().is_ok())?;
    match parts.next().filter(|p| p.parse::<u32>().is_ok()) {
        Some(minor) => Some(format!("{major}.{minor}")),
        None => Some(major.to_owned()),
    }
}

/// One value of an os-release file, unquoted and unescaped as the format describes.
#[cfg(any(target_os = "linux", test))]
fn os_release_value(text: &str, key: &str) -> Option<String> {
    let raw = text
        .lines()
        .find_map(|l| l.trim().strip_prefix(key)?.strip_prefix('='))?
        .trim();
    let value = match raw.chars().next() {
        Some(quote @ ('"' | '\'')) => {
            let inner = raw.strip_prefix(quote)?;
            let mut out = String::new();
            let mut chars = inner.chars();
            while let Some(c) = chars.next() {
                match c {
                    '\\' if quote == '"' => out.extend(chars.next()),
                    c if c == quote => break,
                    c => out.push(c),
                }
            }
            out
        }
        _ => raw.to_owned(),
    };
    Some(value.trim().to_owned()).filter(|v| !v.is_empty())
}

/// NAME and VERSION_ID of an os-release file, e.g. "Ubuntu 24.04" or "Arch Linux".
#[cfg(any(target_os = "linux", test))]
fn linux_distro(os_release: &str) -> Option<String> {
    let name = os_release_value(os_release, "NAME")?;
    Some(match os_release_value(os_release, "VERSION_ID") {
        Some(version) => format!("{name} {version}"),
        None => name,
    })
}

/// A graphics card name from `lspci`'s vendor and device, e.g. "NVIDIA Corporation" and
/// "AD104 [GeForce RTX 4070 Ti]" → "NVIDIA GeForce RTX 4070 Ti". The bracket holds the
/// marketing name; the part before it is the chip's code name.
#[cfg(any(target_os = "linux", test))]
fn gpu_model_name(vendor: &str, device: &str) -> String {
    let lower = vendor.to_ascii_lowercase();
    let short = if lower.contains("nvidia") {
        "NVIDIA"
    } else if lower.contains("intel") {
        "Intel"
    } else if lower.contains("advanced micro") || lower.contains("amd") {
        "AMD"
    } else {
        vendor.split_whitespace().next().unwrap_or_default()
    };
    let name = device
        .rfind('[')
        .and_then(|start| {
            let rest = &device[start + 1..];
            rest.find(']').map(|end| &rest[..end])
        })
        .unwrap_or(device)
        .trim();
    if name
        .to_ascii_lowercase()
        .starts_with(&short.to_ascii_lowercase())
    {
        name.to_owned()
    } else {
        format!("{short} {name}")
    }
}

/// The Windows edition, e.g. "Windows 11 Pro". The registry's ProductName still says
/// "Windows 10" on Windows 11, so the build number decides (Windows 11 starts at 22000).
#[cfg(any(windows, test))]
fn windows_distro(
    product_name: Option<&str>,
    edition_id: Option<&str>,
    build: Option<u32>,
) -> Option<String> {
    let product = product_name.map(str::trim).filter(|p| !p.is_empty())?;
    let mut name = if build.is_some_and(|b| b >= 22_000) {
        product.replacen("Windows 10", "Windows 11", 1)
    } else {
        product.to_owned()
    };
    // Some installs name only "Windows 10"; the edition id ("Professional") then adds it.
    if name.split_whitespace().count() <= 2
        && let Some(edition) = edition_id.map(str::trim).filter(|e| !e.is_empty())
    {
        name = format!("{name} {edition}");
    }
    Some(name)
}

/// "10" or "11" from the build number.
#[cfg(any(windows, test))]
fn windows_version(build: Option<u32>) -> Option<String> {
    match build? {
        b if b >= 22_000 => Some("11".to_owned()),
        b if b >= 10_240 => Some("10".to_owned()),
        _ => None,
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use std::ffi::CStr;

    fn sysctl(name: &CStr) -> Option<Vec<u8>> {
        let mut size = 0usize;
        // SAFETY: a null buffer asks only for the size, which the call writes into `size`.
        let status = unsafe {
            libc::sysctlbyname(
                name.as_ptr(),
                std::ptr::null_mut(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        if status != 0 || size == 0 {
            return None;
        }
        let mut value = vec![0u8; size];
        // SAFETY: `value` holds `size` bytes, as the call was told.
        let status = unsafe {
            libc::sysctlbyname(
                name.as_ptr(),
                value.as_mut_ptr().cast(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        (status == 0).then(|| {
            value.truncate(size);
            value
        })
    }

    pub(super) fn sysctl_string(name: &CStr) -> Option<String> {
        let bytes = sysctl(name)?;
        let text = bytes.split(|b| *b == 0).next()?;
        String::from_utf8(text.to_vec()).ok()
    }

    pub(super) fn sysctl_u64(name: &CStr) -> Option<u64> {
        let bytes: [u8; 8] = sysctl(name)?.try_into().ok()?;
        Some(u64::from_ne_bytes(bytes))
    }
}

#[cfg(windows)]
mod windows {
    use windows_registry::LOCAL_MACHINE;

    use super::Hardware;

    /// The display adapter class; each numbered subkey is one installed adapter driver.
    const DISPLAY_CLASS: &str =
        r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";

    pub(super) fn hardware() -> Hardware {
        let current = LOCAL_MACHINE.open(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
        let value = |name: &str| current.as_ref().ok()?.get_string(name).ok();
        let build = value("CurrentBuildNumber")
            .or_else(|| value("CurrentBuild"))
            .and_then(|b| b.trim().parse::<u32>().ok());
        let cpu = LOCAL_MACHINE
            .open(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0")
            .ok()
            .and_then(|key| key.get_string("ProcessorNameString").ok());
        let gpus = (0..16)
            .filter_map(|index| {
                let key = LOCAL_MACHINE
                    .open(format!(r"{DISPLAY_CLASS}\{index:04}"))
                    .ok()?;
                key.get_string("DriverDesc").ok()
            })
            .filter(|desc| !is_virtual_adapter(desc))
            .collect();
        Hardware {
            cpu,
            gpus,
            ram_bytes: total_memory(),
            os_version: super::windows_version(build),
            os_distro: super::windows_distro(
                value("ProductName").as_deref(),
                value("EditionID").as_deref(),
                build,
            ),
        }
    }

    /// Adapters that are no graphics card: the fallback driver and remote sessions.
    fn is_virtual_adapter(desc: &str) -> bool {
        let lower = desc.to_ascii_lowercase();
        lower.contains("microsoft basic") || lower.contains("remote")
    }

    fn total_memory() -> Option<u64> {
        use ::windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        let mut status = MEMORYSTATUSEX {
            dwLength: u32::try_from(std::mem::size_of::<MEMORYSTATUSEX>()).ok()?,
            ..Default::default()
        };
        // SAFETY: `status` is a valid MEMORYSTATUSEX with its length set, as the call requires.
        unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
        Some(status.ullTotalPhys)
    }
}

/// Renderer and version from `glxinfo -B` (Mesa or NVIDIA), when installed.
#[cfg(target_os = "linux")]
fn opengl() -> Option<String> {
    let out = tool("glxinfo", &["-B"])?;
    let field = |name: &str| {
        out.lines()
            .find_map(|l| l.trim().strip_prefix(name).map(|v| v.trim().to_owned()))
    };
    Some(format!(
        "{}; {}",
        field("OpenGL renderer string:")?,
        field("OpenGL version string:")?
    ))
}

#[cfg(not(target_os = "linux"))]
fn opengl() -> Option<String> {
    None
}

#[cfg(target_os = "linux")]
fn memory() -> Option<String> {
    let info = read("/proc/meminfo")?;
    let kib = |name: &str| {
        info.lines()
            .find_map(|l| l.strip_prefix(name))
            .and_then(|r| r.split_whitespace().next()?.parse::<u64>().ok())
    };
    Some(format!(
        "{} MiB total, {} MiB available",
        kib("MemTotal:")? / 1024,
        kib("MemAvailable:")? / 1024
    ))
}

#[cfg(not(target_os = "linux"))]
fn memory() -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collects_at_least_the_os_and_the_instruction_sets() {
        let lines = collect();
        assert!(lines.iter().any(|l| l.starts_with("os: ")), "{lines:?}");
        #[cfg(target_arch = "x86_64")]
        assert!(instruction_sets().contains(&"sse2"));
    }

    #[test]
    fn the_kernel_version_is_cut_to_major_and_minor() {
        assert_eq!(
            short_kernel_version("6.17.5-arch1-1").as_deref(),
            Some("6.17")
        );
        assert_eq!(
            short_kernel_version("6.8.0-45-generic\n").as_deref(),
            Some("6.8")
        );
        assert_eq!(
            short_kernel_version("15.1-RELEASE-p2").as_deref(),
            Some("15.1")
        );
        assert_eq!(short_kernel_version("6").as_deref(), Some("6"));
        assert_eq!(short_kernel_version("custom"), None);
    }

    #[test]
    fn the_distribution_is_name_and_version_id() {
        let ubuntu = "PRETTY_NAME=\"Ubuntu 24.04.1 LTS\"\nNAME=\"Ubuntu\"\nVERSION_ID=\"24.04\"\n";
        assert_eq!(linux_distro(ubuntu).as_deref(), Some("Ubuntu 24.04"));
        let fedora = "NAME='Fedora Linux'\nVERSION_ID=41\n";
        assert_eq!(linux_distro(fedora).as_deref(), Some("Fedora Linux 41"));
        let arch = "NAME=\"Arch Linux\"\nPRETTY_NAME=\"Arch Linux\"\nBUILD_ID=rolling\n";
        assert_eq!(linux_distro(arch).as_deref(), Some("Arch Linux"));
        let cachy = "NAME=CachyOS\n";
        assert_eq!(linux_distro(cachy).as_deref(), Some("CachyOS"));
        let escaped = "NAME=\"My \\\"Linux\\\"\"\nVERSION_ID=\"1\"\n";
        assert_eq!(linux_distro(escaped).as_deref(), Some("My \"Linux\" 1"));
        assert_eq!(linux_distro("VERSION_ID=1\n"), None);
        assert_eq!(linux_distro(""), None);
    }

    #[test]
    fn graphics_cards_are_named_by_their_marketing_name() {
        assert_eq!(
            gpu_model_name("NVIDIA Corporation", "AD104 [GeForce RTX 4070 Ti]"),
            "NVIDIA GeForce RTX 4070 Ti"
        );
        assert_eq!(
            gpu_model_name(
                "Advanced Micro Devices, Inc. [AMD/ATI]",
                "Navi 31 [Radeon RX 7900 XT/7900 XTX/7900M]"
            ),
            "AMD Radeon RX 7900 XT/7900 XTX/7900M"
        );
        assert_eq!(
            gpu_model_name("Intel Corporation", "Alder Lake-P GT2 [Iris Xe Graphics]"),
            "Intel Iris Xe Graphics"
        );
        assert_eq!(
            gpu_model_name("Intel Corporation", "Intel Arc A770"),
            "Intel Arc A770"
        );
    }

    #[test]
    fn the_windows_edition_follows_the_build() {
        assert_eq!(
            windows_distro(Some("Windows 10 Home"), Some("Core"), Some(19045)).as_deref(),
            Some("Windows 10 Home")
        );
        assert_eq!(
            windows_distro(Some("Windows 10 Pro"), Some("Professional"), Some(22631)).as_deref(),
            Some("Windows 11 Pro")
        );
        assert_eq!(
            windows_distro(Some("Windows 10"), Some("Professional"), Some(26100)).as_deref(),
            Some("Windows 11 Professional")
        );
        assert_eq!(
            windows_distro(None, Some("Professional"), Some(22631)),
            None
        );
        assert_eq!(windows_distro(Some("  "), None, None), None);
        assert_eq!(windows_version(Some(22631)).as_deref(), Some("11"));
        assert_eq!(windows_version(Some(19045)).as_deref(), Some("10"));
        assert_eq!(windows_version(Some(9600)), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn this_machine_reports_its_memory_and_kernel() {
        let hardware = hardware();
        assert!(hardware.ram_bytes.is_some_and(|b| b > 0));
        assert!(hardware.os_version.is_some());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_missing_tool_is_none() {
        assert!(tool("mumcord-no-such-tool", &["--version"]).is_none());
    }
}
