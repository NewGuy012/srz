#[cfg(any(target_os = "macos", target_os = "windows"))]
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HardwareTier {
    Tier8GB,
    Tier16GB,
    Tier32GB,
    Tier64GBPlus,
}

impl HardwareTier {
    fn from_bytes(bytes: u64) -> Self {
        let gib = bytes / (1024 * 1024 * 1024);
        if gib <= 10 {
            HardwareTier::Tier8GB
        } else if gib <= 20 {
            HardwareTier::Tier16GB
        } else if gib <= 40 {
            HardwareTier::Tier32GB
        } else {
            HardwareTier::Tier64GBPlus
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            HardwareTier::Tier8GB => "8 GB Tier (Lightweight / Thin-and-Light)",
            HardwareTier::Tier16GB => "16 GB Tier (Standard Developer Laptop)",
            HardwareTier::Tier32GB => "24–36 GB Tier (High-End Pro / Max Laptop)",
            HardwareTier::Tier64GBPlus => "64 GB+ Tier (Workstation / Studio)",
        }
    }
}

#[derive(Debug, Clone)]
pub struct HardwareProfile {
    pub total_memory_bytes: u64,
    pub total_memory_gb: f64,
    pub chip_name: String,
    pub tier: HardwareTier,
    pub recommended_context: usize,
    pub recommended_context_display: String,
    pub recommended_launch_command: String,
    pub ollama_launch_command: String,
}

static DETECTED_PROFILE: std::sync::LazyLock<HardwareProfile> = std::sync::LazyLock::new(|| {
    let (total_memory_bytes, chip_name) = detect_host_specs();
    HardwareProfile::from_specs(
        total_memory_bytes.unwrap_or(16 * 1024 * 1024 * 1024),
        chip_name.unwrap_or_else(|| "Standard CPU".to_string()),
    )
});

impl HardwareProfile {
    /// Returns the cached host hardware profile without re-spawning OS probes.
    pub fn detect() -> &'static Self {
        &DETECTED_PROFILE
    }

    pub(crate) fn from_specs(total_memory_bytes: u64, chip_name: String) -> Self {
        let chip_name = crate::ui::sanitize_title(&chip_name);
        let total_memory_gb = total_memory_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
        let tier = HardwareTier::from_bytes(total_memory_bytes);

        let recommended_context = match tier {
            HardwareTier::Tier8GB => 8_192,
            HardwareTier::Tier16GB => 32_768,
            HardwareTier::Tier32GB => 65_536,
            HardwareTier::Tier64GBPlus => 131_072,
        };
        let recommended_context_display = format_context_tokens(recommended_context);

        let recommended_launch_command =
            format!("llama-server -m <model.gguf> -c {recommended_context} --port 9931");
        let ollama_launch_command =
            format!("OLLAMA_CONTEXT_LENGTH={recommended_context} ollama run <model>");

        Self {
            total_memory_bytes,
            total_memory_gb,
            chip_name,
            tier,
            recommended_context,
            recommended_context_display,
            recommended_launch_command,
            ollama_launch_command,
        }
    }

    pub(crate) fn one_pass_token_ceiling(&self) -> usize {
        self.recommended_context * 7 / 10
    }

    fn host_json(&self) -> serde_json::Value {
        serde_json::json!({
            "device": self.chip_name,
            "total_memory_bytes": self.total_memory_bytes,
            "total_memory_gb": self.total_memory_gb,
            "tier": self.tier.display_name(),
        })
    }

    pub(crate) fn to_json_value(&self) -> serde_json::Value {
        let mut obj = match self.host_json() {
            serde_json::Value::Object(m) => m,
            _ => serde_json::Map::new(),
        };
        if let serde_json::Value::Object(extra) = serde_json::json!({
            "recommended_context": self.recommended_context,
            "recommended_context_display": self.recommended_context_display,
            "recommended_launch_command": self.recommended_launch_command,
            "ollama_launch_command": self.ollama_launch_command,
            "one_pass_token_ceiling": self.one_pass_token_ceiling(),
        }) {
            obj.extend(extra);
        }
        serde_json::Value::Object(obj)
    }

    pub(crate) fn to_recommend_report_json(&self) -> serde_json::Value {
        serde_json::json!({
            "hardware": self.host_json(),
            "recommendations": {
                "context_window": self.recommended_context,
                "context_display": self.recommended_context_display,
                "one_pass_token_ceiling": self.one_pass_token_ceiling(),
            },
            "launch_commands": {
                "llama_server": self.recommended_launch_command,
                "ollama": self.ollama_launch_command,
            }
        })
    }
}

/// Formats a token count as a compact display label (e.g. `"32k ctx"`).
pub(crate) fn format_context_tokens(tokens: usize) -> String {
    if tokens >= 1024 && tokens.is_multiple_of(1024) {
        format!("{}k ctx", tokens / 1024)
    } else if tokens >= 1000 {
        format!("{}k ctx", tokens / 1000)
    } else {
        format!("{} ctx", tokens)
    }
}

#[cfg(target_os = "macos")]
fn sysctl_value(key: &str) -> Option<String> {
    let output = Command::new("/usr/sbin/sysctl")
        .args(["-n", key])
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
}

fn detect_host_specs() -> (Option<u64>, Option<String>) {
    #[cfg(target_os = "macos")]
    {
        let mem = sysctl_value("hw.memsize").and_then(|s| s.parse::<u64>().ok());
        let chip = sysctl_value("machdep.cpu.brand_string").or_else(|| sysctl_value("hw.model"));
        (mem, chip)
    }

    #[cfg(target_os = "linux")]
    {
        let mem = std::fs::read_to_string("/proc/meminfo").ok().and_then(|c| {
            c.lines().find_map(|line| {
                line.strip_prefix("MemTotal:")?
                    .split_whitespace()
                    .next()?
                    .parse::<u64>()
                    .ok()?
                    .checked_mul(1024)
            })
        });

        let chip = std::fs::read_to_string("/proc/cpuinfo")
            .ok()
            .and_then(|c| {
                c.lines().find_map(|line| {
                    ["model name", "Hardware", "Processor"]
                        .iter()
                        .any(|p| line.starts_with(p))
                        .then(|| {
                            line.split(':')
                                .nth(1)
                                .map(|v| v.trim().to_string())
                                .filter(|v| !v.is_empty())
                        })
                        .flatten()
                })
            })
            .or_else(|| {
                [
                    "/sys/firmware/devicetree/base/model",
                    "/sys/devices/virtual/dmi/id/product_name",
                ]
                .iter()
                .find_map(|p| {
                    std::fs::read_to_string(p)
                        .ok()
                        .map(|s| s.trim_matches(['\0', ' ', '\n', '\r']).to_string())
                        .filter(|s| !s.is_empty())
                })
            });
        (mem, chip)
    }

    #[cfg(target_os = "windows")]
    {
        let env_chip = std::env::var("PROCESSOR_IDENTIFIER")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let ps = crate::fs_util::system_root_bin(r"WindowsPowerShell\v1.0\powershell.exe");
        let ps_cmd = if env_chip.is_some() {
            "(Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory"
        } else {
            "$m=(Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory; $c=(Get-CimInstance Win32_Processor | Select-Object -First 1).Name; \"$m`n$c\""
        };
        if let Ok(output) = Command::new(ps)
            .args(["-NoProfile", "-Command", ps_cmd])
            .output()
            && output.status.success()
            && let Ok(text) = std::str::from_utf8(&output.stdout)
        {
            let mut lines = text.lines();
            let mem = lines.next().and_then(|s| s.trim().parse::<u64>().ok());
            let chip = env_chip.or_else(|| {
                lines
                    .next()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            });
            return (mem, chip);
        }
        (None, env_chip)
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    (None, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_profile_from_specs_and_formatting() {
        for (gb, tier, ctx, ctx_disp) in [
            (8, HardwareTier::Tier8GB, 8_192, "8k ctx"),
            (16, HardwareTier::Tier16GB, 32_768, "32k ctx"),
            (32, HardwareTier::Tier32GB, 65_536, "64k ctx"),
            (64, HardwareTier::Tier64GBPlus, 131_072, "128k ctx"),
        ] {
            let p = HardwareProfile::from_specs(gb * 1024 * 1024 * 1024, "Test CPU".to_string());
            assert_eq!((p.tier, p.recommended_context), (tier, ctx));
            assert_eq!(p.recommended_context_display, ctx_disp);
            assert!(p.recommended_launch_command.contains(&format!("-c {ctx}")));
            assert!(p.ollama_launch_command.contains(&format!("={ctx} ")));
            assert_eq!(p.one_pass_token_ceiling(), ctx * 7 / 10);
            let json = p.to_recommend_report_json();
            assert!(json["recommendations"].get("model_id").is_none());
        }
        assert_eq!(format_context_tokens(4000), "4k ctx");
        assert_eq!(format_context_tokens(512), "512 ctx");
    }
}
