//! Clasifica los modelos devueltos por los catálogos oficiales y aplica filtros.
use ai_providers::ModelInfo;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Hash)]
pub enum Capability {
    Coding,
    Reasoning,
    Multimodal,
    Fast,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScannedModel {
    pub provider: String,
    pub info: ModelInfo,
    /// `None` = no comprobado (desconocido).
    pub available: Option<bool>,
    pub favorite: bool,
    /// Deducidas del NOMBRE del modelo; son heurísticas, no datos del proveedor.
    pub capabilities: Vec<Capability>,
}

pub fn infer_capabilities(model_id: &str) -> Vec<Capability> {
    let id = model_id.to_lowercase();
    let mut c = vec![];
    if ["code", "coder", "codestral", "devstral"]
        .iter()
        .any(|k| id.contains(k))
    {
        c.push(Capability::Coding);
    }
    if ["reason", "r1", "o1", "o3", "thinking"]
        .iter()
        .any(|k| id.contains(k))
    {
        c.push(Capability::Reasoning);
    }
    if ["vision", "-vl", "multimodal", "gemini", "4o"]
        .iter()
        .any(|k| id.contains(k))
    {
        c.push(Capability::Multimodal);
    }
    if ["flash", "mini", "instant", "haiku", "8b"]
        .iter()
        .any(|k| id.contains(k))
    {
        c.push(Capability::Fast);
    }
    c
}

pub fn from_catalog(provider: &str, models: Vec<ModelInfo>) -> Vec<ScannedModel> {
    models
        .into_iter()
        .map(|info| {
            let capabilities = infer_capabilities(&info.id);
            ScannedModel {
                provider: provider.into(),
                info,
                available: None,
                favorite: false,
                capabilities,
            }
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    All,
    Free,
    Paid,
    Available,
    Unavailable,
    Favorites,
    Capability(Capability),
}

pub fn apply_filter(models: &[ScannedModel], f: Filter) -> Vec<&ScannedModel> {
    models
        .iter()
        .filter(|m| match f {
            Filter::All => true,
            Filter::Free => m.info.is_free == Some(true),
            Filter::Paid => m.info.is_free == Some(false),
            Filter::Available => m.available == Some(true),
            Filter::Unavailable => m.available == Some(false),
            Filter::Favorites => m.favorite,
            Filter::Capability(c) => m.capabilities.contains(&c),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mi(id: &str, free: Option<bool>) -> ModelInfo {
        ModelInfo {
            is_free: free,
            ..ModelInfo::unknown(id)
        }
    }

    #[test]
    fn unknown_pricing_is_neither_free_nor_paid() {
        let s = from_catalog(
            "p",
            vec![mi("a", Some(true)), mi("b", Some(false)), mi("c", None)],
        );
        assert_eq!(apply_filter(&s, Filter::Free).len(), 1);
        assert_eq!(apply_filter(&s, Filter::Paid).len(), 1);
        assert_eq!(apply_filter(&s, Filter::All).len(), 3);
        assert_eq!(apply_filter(&s, Filter::Available).len(), 0);
    }

    #[test]
    fn infers_capabilities_from_name() {
        let s = from_catalog(
            "p",
            vec![mi("qwen-coder-32b", None), mi("deepseek-r1", None)],
        );
        assert_eq!(
            apply_filter(&s, Filter::Capability(Capability::Coding)).len(),
            1
        );
        assert_eq!(
            apply_filter(&s, Filter::Capability(Capability::Reasoning)).len(),
            1
        );
    }
}
