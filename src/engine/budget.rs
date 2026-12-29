use crate::system::hardware::{HardwareProfile, format_context_tokens};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerCapabilities {
    pub endpoint: String,
    pub model_id: String,
    pub n_ctx: usize,
    pub backend_kind: String,
    #[serde(skip)]
    pub(crate) n_ctx_detected: bool,
}

const MIN_CONTEXT_WINDOW: usize = 2_048;
const MAX_CONTEXT_WINDOW: usize = 2_097_152;
const SEVERELY_LOW_CONTEXT: usize = 8_192;
const SEVERELY_LOW_MIN_RECOMMENDED: usize = 32_768;

#[derive(Debug, Clone, Copy)]
pub(crate) struct DynamicBudget {
    #[cfg(test)]
    pub n_ctx: usize,
    pub max_completion: u32,
    pub single_pass_threshold: usize,
    pub ask_doc_budget: usize,
    pub ask_hist_budget: usize,
}

impl DynamicBudget {
    pub(crate) fn new(n_ctx: usize, cli_max_tokens: Option<u32>) -> Self {
        let n_ctx = clamp_context_window(n_ctx);
        let max_completion_cap = u32::try_from(n_ctx / 3).unwrap_or(u32::MAX);
        let max_completion = match cli_max_tokens {
            Some(m) if m > 0 => m.min(max_completion_cap),
            _ => ((n_ctx / 4).clamp(1024, 8192) as u32).min(max_completion_cap),
        };
        let system_margin = 500usize;
        let cushion = (n_ctx / 20).clamp(200, 1600);
        let overhead = (max_completion as usize)
            .saturating_add(system_margin)
            .saturating_add(cushion);
        let usable = n_ctx.saturating_sub(overhead);

        Self {
            #[cfg(test)]
            n_ctx,
            max_completion,
            single_pass_threshold: usable,
            ask_doc_budget: usable / 2,
            ask_hist_budget: usable.saturating_mul(4) / 10,
        }
    }
}

#[inline]
pub(crate) fn clamp_context_window(n: usize) -> usize {
    n.clamp(MIN_CONTEXT_WINDOW, MAX_CONTEXT_WINDOW)
}

fn format_input_tokens(tokens: usize) -> String {
    if tokens >= 1000 {
        format!("~{}k tokens", (tokens + 500) / 1000)
    } else {
        format!("{tokens} tokens")
    }
}

pub(crate) fn backend_context_hint(backend_kind: &str, target_ctx: usize) -> String {
    match backend_kind {
        "llama.cpp" => {
            format!(
                "Raise context length in your LLM runner (or pass -c {target_ctx} to llama-server)"
            )
        }
        "ollama" => {
            format!("Raise context length in Ollama (or set OLLAMA_CONTEXT_LENGTH={target_ctx})")
        }
        _ => format!(
            "Raise context length in your LLM runner to {}",
            format_context_tokens(target_ctx)
        ),
    }
}

fn context_clamp_hint_target(probed: usize, cfg: usize, hw: &HardwareProfile) -> usize {
    if probed < hw.recommended_context {
        hw.recommended_context
    } else {
        hw.recommended_context.max(cfg)
    }
}

/// Formats a doctor notice when live server `n_ctx` clamps config or trails the hardware tier.
pub(crate) fn format_doctor_context_notice(
    caps: &ServerCapabilities,
    configured: Option<usize>,
    hw: &HardwareProfile,
) -> Option<String> {
    let ctx_label = format_context_tokens(caps.n_ctx);
    if let Some(cfg) = configured
        && caps.n_ctx_detected
        && cfg > caps.n_ctx
    {
        let cfg_label = format_context_tokens(cfg);
        let target = context_clamp_hint_target(caps.n_ctx, cfg, hw);
        return Some(format!(
            "Server context ({ctx_label}) is smaller than configured context_window ({cfg_label}); srz will clamp to {ctx_label}. {}.",
            backend_context_hint(&caps.backend_kind, target)
        ));
    }
    if caps.n_ctx < hw.recommended_context {
        return Some(format!(
            "Server context ({ctx_label}) is below recommended {} for single-pass summaries. {}.",
            hw.recommended_context_display,
            backend_context_hint(&caps.backend_kind, hw.recommended_context)
        ));
    }
    None
}

/// Formats an upfront warning when a local server's live `n_ctx` clamps config or limits quality.
pub(crate) fn format_context_warning(
    caps: &ServerCapabilities,
    configured: Option<usize>,
    compressed_tokens: Option<usize>,
    hw: &HardwareProfile,
) -> Option<String> {
    if !caps.n_ctx_detected {
        return None;
    }
    let probed = caps.n_ctx;
    let probed_label = format_context_tokens(probed);
    let rec_label = &hw.recommended_context_display;

    if let Some(cfg) = configured {
        if cfg > probed {
            let cfg_label = format_context_tokens(cfg);
            let hint_target = context_clamp_hint_target(probed, cfg, hw);
            let runner_hint = backend_context_hint(&caps.backend_kind, hint_target);
            return Some(match compressed_tokens {
                Some(toks) => format!(
                    "Server context ({probed_label}) is smaller than configured context_window ({cfg_label}); clamped to {probed_label} and compressed {} input. {runner_hint}.",
                    format_input_tokens(toks)
                ),
                None => format!(
                    "Server context ({probed_label}) is smaller than configured context_window ({cfg_label}); using {probed_label}. {runner_hint}."
                ),
            });
        }
        // User intentionally capped context_window <= live server n_ctx.
        return None;
    }

    let runner_hint = backend_context_hint(&caps.backend_kind, hw.recommended_context);
    if let Some(toks) = compressed_tokens
        && probed < hw.recommended_context
    {
        return Some(format!(
            "Input ({}) was compressed to fit {probed_label} server context (your hardware supports {rec_label}). {runner_hint} for higher fidelity.",
            format_input_tokens(toks)
        ));
    }

    if probed <= SEVERELY_LOW_CONTEXT && hw.recommended_context >= SEVERELY_LOW_MIN_RECOMMENDED {
        return Some(format!(
            "Server context is {probed_label} (your hardware supports {rec_label}). {runner_hint} for better quality on longer inputs."
        ));
    }

    None
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ModelInfoMeta {
    #[serde(default)]
    n_ctx: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ModelStatus {
    #[serde(default)]
    value: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct ModelInfo {
    pub id: String,
    #[serde(default)]
    pub owned_by: Option<String>,
    #[serde(default)]
    aliases: Vec<String>,
    #[serde(default)]
    status: Option<ModelStatus>,
    #[serde(default)]
    meta: Option<ModelInfoMeta>,
    #[serde(default)]
    context_length: Option<usize>,
    #[serde(default)]
    max_model_len: Option<usize>,
}

impl ModelInfo {
    /// Returns the discovered context window (runtime `meta.n_ctx` > `context_length` > `max_model_len`).
    pub(crate) fn context_window(&self) -> Option<usize> {
        self.meta
            .as_ref()
            .and_then(|m| m.n_ctx)
            .filter(|&c| c > 0)
            .or(self.context_length.filter(|&c| c > 0))
            .or(self.max_model_len.filter(|&c| c > 0))
    }

    pub(crate) fn is_loaded(&self) -> bool {
        self.status
            .as_ref()
            .and_then(|s| s.value.as_deref())
            .is_some_and(|v| v.eq_ignore_ascii_case("loaded"))
    }

    pub(crate) fn matches_model_id(&self, target: &str) -> bool {
        self.id == target || self.aliases.iter().any(|a| a == target)
    }
}

pub(crate) enum ModelSelection<'a> {
    Selected(&'a ModelInfo),
    Ambiguous(Vec<&'a ModelInfo>),
    Empty,
}

/// Selects a model automatically: uniquely `loaded` model first, else sole returned model.
pub(crate) fn select_auto_model(models: &[ModelInfo]) -> ModelSelection<'_> {
    if models.is_empty() {
        return ModelSelection::Empty;
    }
    let loaded: Vec<&ModelInfo> = models.iter().filter(|m| m.is_loaded()).collect();
    match loaded.as_slice() {
        [single] => ModelSelection::Selected(single),
        [_, _, ..] => ModelSelection::Ambiguous(loaded),
        [] if models.len() == 1 => ModelSelection::Selected(&models[0]),
        [] => ModelSelection::Ambiguous(models.iter().collect()),
    }
}

#[derive(Deserialize)]
pub(crate) struct ModelsListResponse {
    #[serde(default)]
    pub data: Vec<ModelInfo>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_model_info_deserialization_and_context_discovery() {
        let llamacpp_json = r#"{"id":"ggml-org/gemma-4-E4B-it-GGUF:Q8_0","aliases":["gemma-4-E4B-it-Q8_0"],"context_length":131072,"meta":{"n_ctx":65536}}"#;
        let model: ModelInfo = serde_json::from_str(llamacpp_json).unwrap();
        assert_eq!(model.context_window(), Some(65536));
        assert!(model.matches_model_id("gemma-4-E4B-it-Q8_0"));
        assert!(!model.matches_model_id("llama-3"));

        let vllm_model: ModelInfo =
            serde_json::from_str(r#"{"id":"Llama-3-8B","max_model_len":8192}"#).unwrap();
        assert_eq!(vllm_model.context_window(), Some(8192));

        let minimal: ModelInfo = serde_json::from_str(r#"{"id":"generic"}"#).unwrap();
        assert_eq!(minimal.context_window(), None);
        assert!(!minimal.is_loaded());

        let loaded: ModelInfo =
            serde_json::from_str(r#"{"id":"m-loaded","status":{"value":"loaded"}}"#).unwrap();
        let unloaded: ModelInfo =
            serde_json::from_str(r#"{"id":"m-unloaded","status":{"value":"unloaded"}}"#).unwrap();
        let loading: ModelInfo =
            serde_json::from_str(r#"{"id":"m-loading","status":{"value":"loading"}}"#).unwrap();
        assert!(loaded.is_loaded() && !unloaded.is_loaded() && !loading.is_loaded());

        assert!(matches!(select_auto_model(&[]), ModelSelection::Empty));
        assert!(matches!(
            select_auto_model(std::slice::from_ref(&minimal)),
            ModelSelection::Selected(m) if m.id == "generic"
        ));
        assert!(matches!(
            select_auto_model(&[unloaded.clone(), loaded.clone(), loading]),
            ModelSelection::Selected(m) if m.id == "m-loaded"
        ));
        assert!(matches!(
            select_auto_model(&[loaded.clone(), loaded]),
            ModelSelection::Ambiguous(list) if list.len() == 2
        ));
        assert!(matches!(
            select_auto_model(&[minimal, unloaded]),
            ModelSelection::Ambiguous(list) if list.len() == 2
        ));
    }

    #[test]
    fn test_dynamic_budget_sizing_and_clamping() {
        for (input_ctx, cli_max, expected_ctx, expected_comp) in [
            (10, None, MIN_CONTEXT_WINDOW, 682),
            (4096, None, 4096, 1024),
            (32_768, None, 32_768, 8192),
            (32_768, Some(2048), 32_768, 2048),
            (
                usize::MAX,
                Some(u32::MAX),
                MAX_CONTEXT_WINDOW,
                (MAX_CONTEXT_WINDOW / 3) as u32,
            ),
        ] {
            let b = DynamicBudget::new(input_ctx, cli_max);
            assert_eq!(b.n_ctx, expected_ctx);
            assert_eq!(b.max_completion, expected_comp);
            assert!(b.single_pass_threshold < expected_ctx);
        }
    }

    #[test]
    fn test_format_context_warning_tiers_clamping_and_backends() {
        let hw32 = HardwareProfile::from_specs(32 * 1024 * 1024 * 1024, "Test CPU".into());
        let hw8 = HardwareProfile::from_specs(8 * 1024 * 1024 * 1024, "Low RAM".into());
        let caps = |n_ctx, backend_kind: &str, detected| ServerCapabilities {
            endpoint: "http://localhost:9931/v1".into(),
            model_id: "m".into(),
            n_ctx,
            backend_kind: backend_kind.into(),
            n_ctx_detected: detected,
        };

        // Undetected / remote never warns.
        assert!(
            format_context_warning(&caps(4096, "remote", false), None, Some(20_000), &hw32)
                .is_none()
        );
        assert!(
            format_context_warning(&caps(4096, "llama.cpp", false), Some(65_536), None, &hw32)
                .is_none()
        );

        // Mismatch clamp warns with and without compression; targets recommended or configured.
        let clamp_plain =
            format_context_warning(&caps(4096, "llama.cpp", true), Some(65_536), None, &hw32)
                .unwrap();
        assert!(clamp_plain.contains("4k ctx") && clamp_plain.contains("64k ctx"));
        assert!(clamp_plain.contains("using 4k ctx") && clamp_plain.contains("-c 65536"));

        let clamp_comp = format_context_warning(
            &caps(4096, "ollama", true),
            Some(32_768),
            Some(12_400),
            &hw32,
        )
        .unwrap();
        assert!(clamp_comp.contains("clamped to 4k ctx") && clamp_comp.contains("~12k tokens"));
        assert!(clamp_comp.contains("OLLAMA_CONTEXT_LENGTH=65536"));

        let clamp_above_hw = format_context_warning(
            &caps(65_536, "openai-compatible", true),
            Some(131_072),
            None,
            &hw32,
        )
        .unwrap();
        assert!(clamp_above_hw.contains("128k ctx"));

        // Intentional cap (configured <= live) stays silent even if low or compressed.
        assert!(
            format_context_warning(
                &caps(65_536, "llama.cpp", true),
                Some(4096),
                Some(9000),
                &hw32
            )
            .is_none()
        );
        assert!(
            format_context_warning(&caps(4096, "llama.cpp", true), Some(4096), None, &hw32)
                .is_none()
        );

        // Compressed below recommendation warns even past 70% of recommended (no upper gate).
        let huge_comp = format_context_warning(
            &caps(16_384, "openai-compatible", true),
            None,
            Some(120_000),
            &hw32,
        )
        .unwrap();
        assert!(huge_comp.contains("~120k tokens") && huge_comp.contains("16k ctx"));
        assert!(huge_comp.contains("your hardware supports 64k ctx"));
        assert!(huge_comp.contains("Raise context length in your LLM runner to 64k ctx"));

        // Severely low (<=8k) warns immediately on 32k+ hardware, but not on 8k tier.
        let low =
            format_context_warning(&caps(4096, "llama.cpp", true), None, None, &hw32).unwrap();
        assert!(low.contains("4k ctx") && low.contains("64k ctx"));
        assert!(format_context_warning(&caps(4096, "llama.cpp", true), None, None, &hw8).is_none());

        // Moderate uncompressed (16k-32k on 64k tier) stays silent.
        assert!(
            format_context_warning(&caps(16_384, "llama.cpp", true), None, None, &hw32).is_none()
        );
        assert!(
            format_context_warning(&caps(32_768, "llama.cpp", true), None, None, &hw32).is_none()
        );
    }
}
