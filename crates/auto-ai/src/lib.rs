//! AUTO AI: ordena los modelos candidatos según el modo elegido.
use model_scanner::{Capability, ScannedModel};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Auto,
    FreeOnly,
    Fastest,
    BestQuality,
    Coding,
    Reasoning,
}

#[derive(Debug, Clone)]
pub struct Candidate {
    pub model: ScannedModel,
    pub latency_ms: Option<u32>,
    /// Los endpoints locales no facturan por llamada y tienen prioridad en AUTO.
    pub local: bool,
}

/// Orden solicitado por HIMIKO FREE MODEL ROUTER. Los nombres se comparan sobre el
/// identificador publicado por el proveedor; los modelos siguen necesitando precio gratuito
/// confirmado para entrar en la ruta.
fn free_router_priority(c: &Candidate) -> usize {
    let id: String = format!("{} {}", c.model.provider, c.model.info.id)
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    let aliases: [&[&str]; 4] = [
        &[
            "deepseekv41flashfree",
            "deepseekv4flash20260731free",
            "deepseekv4flash0731free",
            "deepseekv41flash1214",
            "deepseekv4flash1214",
            "deepseekv41flash",
        ],
        &[
            "mimov26flashfree",
            "mimov26flashmopdfree",
            "mimov26flash",
            "mimov2flash",
            "mimoflash",
        ],
        &[
            "nemotron35lightningfree",
            "nemotron35lightning",
            "nemotron3lightning",
            "nemotronlightning",
        ],
        &["bigpickle", "bigpicklev"],
    ];
    aliases
        .iter()
        .position(|names| names.iter().any(|name| id.contains(name)))
        .unwrap_or(aliases.len())
}

/// Devuelve los candidatos en orden de preferencia (el resto sirve de respaldo).
/// FREE ONLY solo admite modelos confirmados gratuitos; un precio desconocido se excluye.
/// Los modelos marcados como no disponibles nunca se incluyen.
pub fn rank(cands: &[Candidate], mode: Mode, allow_paid: bool) -> Vec<&Candidate> {
    let mut v: Vec<&Candidate> = cands
        .iter()
        .filter(|c| {
            if c.model.available == Some(false) {
                return false;
            }
            let free = c.model.info.is_free;
            match mode {
                Mode::FreeOnly => c.local || free == Some(true),
                _ => c.local || allow_paid || free == Some(true),
            }
        })
        .filter(|c| match mode {
            Mode::Coding => c.model.capabilities.contains(&Capability::Coding),
            Mode::Reasoning => c.model.capabilities.contains(&Capability::Reasoning),
            _ => true,
        })
        .collect();

    let latency = |c: &Candidate| c.latency_ms.unwrap_or(u32::MAX);
    let ctx = |c: &Candidate| c.model.info.context_length.unwrap_or(0);
    match mode {
        Mode::Fastest => v.sort_by_key(|c| latency(c)),
        Mode::BestQuality => v.sort_by_key(|c| std::cmp::Reverse(ctx(c))),
        Mode::FreeOnly => v.sort_by_key(|c| (!c.local, free_router_priority(c), latency(c))),
        _ => v.sort_by_key(|c| {
            (
                !c.local,
                c.model.info.is_free != Some(true),
                free_router_priority(c),
                latency(c),
            )
        }),
    }
    v
}

/// Solo es seguro reintentar con otro modelo si la solicitud no tuvo efectos secundarios.
pub fn can_fallback(request_is_idempotent: bool, next_is_allowed: bool) -> bool {
    request_is_idempotent && next_is_allowed
}

#[cfg(test)]
mod tests {
    use super::*;
    use ai_providers_shim::mi;

    mod ai_providers_shim {
        use model_scanner::{from_catalog, ScannedModel};
        pub fn mi(id: &str, free: Option<bool>, ctx: u64) -> ScannedModel {
            // ModelInfo se construye vía serde para no depender directamente de ai-providers
            let info = serde_json_free(id, free, ctx);
            from_catalog("p", vec![info]).remove(0)
        }
        fn serde_json_free(id: &str, free: Option<bool>, ctx: u64) -> ai_providers::ModelInfo {
            ai_providers::ModelInfo {
                is_free: free,
                context_length: Some(ctx),
                ..ai_providers::ModelInfo::unknown(id)
            }
        }
    }

    fn c(id: &str, free: Option<bool>, ctx: u64, lat: Option<u32>) -> Candidate {
        Candidate {
            model: mi(id, free, ctx),
            latency_ms: lat,
            local: false,
        }
    }

    #[test]
    fn free_only_never_returns_paid_or_unknown() {
        let v = vec![
            c("a", Some(false), 1, Some(1)),
            c("b", None, 1, Some(1)),
            c("c", Some(true), 1, Some(9)),
        ];
        let r = rank(&v, Mode::FreeOnly, true);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].model.info.id, "c");
    }

    #[test]
    fn fastest_orders_by_latency() {
        let v = vec![
            c("slow", Some(true), 1, Some(900)),
            c("fast", Some(true), 1, Some(50)),
        ];
        assert_eq!(rank(&v, Mode::Fastest, false)[0].model.info.id, "fast");
    }

    #[test]
    fn paid_requires_authorization() {
        let v = vec![c("paid", Some(false), 1, Some(1))];
        assert!(rank(&v, Mode::Auto, false).is_empty());
        assert_eq!(rank(&v, Mode::Auto, true).len(), 1);
    }

    #[test]
    fn unavailable_excluded() {
        let mut x = c("a", Some(true), 1, None);
        x.model.available = Some(false);
        assert!(rank(&[x], Mode::Auto, true).is_empty());
    }

    #[test]
    fn free_router_uses_requested_sequence_then_other_confirmed_free_models() {
        let v = vec![
            c("other-free", Some(true), 1, Some(1)),
            c("big-pickle", Some(true), 1, Some(50)),
            c("nemotron-3.5-lightning-free", Some(true), 1, Some(50)),
            c("xiaomi/mimo-v2.6-flash-mopd:free", Some(true), 1, Some(50)),
            c(
                "deepseek/deepseek-v4-flash-20260731:free",
                Some(true),
                1,
                Some(50),
            ),
            c("paid-deepseek-v4.1-flash-1214", Some(false), 1, Some(0)),
            c("unknown-mimo-v2.6-flash", None, 1, Some(0)),
        ];
        let r = rank(&v, Mode::FreeOnly, false);
        let ids: Vec<_> = r.iter().map(|x| x.model.info.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "deepseek/deepseek-v4-flash-20260731:free",
                "xiaomi/mimo-v2.6-flash-mopd:free",
                "nemotron-3.5-lightning-free",
                "big-pickle",
                "other-free"
            ]
        );
    }

    #[test]
    fn local_model_precedes_cloud_free_and_is_eligible_in_free_only() {
        let mut local = c("llama-local", None, 1, Some(500));
        local.local = true;
        let cloud = c("other-free", Some(true), 1, Some(1));
        let candidates = [cloud, local];
        let ranked = rank(&candidates, Mode::FreeOnly, false);
        assert_eq!(ranked[0].model.info.id, "llama-local");
    }

    #[test]
    fn coding_mode_filters_by_capability() {
        let v = vec![
            c("plain", Some(true), 1, None),
            c("my-coder", Some(true), 1, None),
        ];
        let r = rank(&v, Mode::Coding, false);
        assert_eq!(r.len(), 1);
    }
}
