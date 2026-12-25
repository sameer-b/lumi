//! Embedded offline font catalog and portable Face asset descriptions.

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

pub const CATALOG_JSON: &str = include_str!("../../../src/lumi/font_data/catalog.json");

#[must_use]
pub fn style(font_id: &str) -> Option<String> {
    catalog_entry(font_id)?["render_style"]
        .as_str()
        .map(str::to_owned)
}

#[must_use]
pub fn asset_style(description: &Value) -> Option<String> {
    let hash = description["sha256"].as_str()?;
    let catalog: Value = serde_json::from_str(CATALOG_JSON).ok()?;
    catalog["fonts"]
        .as_array()?
        .iter()
        .find(|entry| entry["sha256"] == hash)?["render_style"]
        .as_str()
        .map(str::to_owned)
}

#[must_use]
pub fn asset_description(font_id: &str, asset_name: &str) -> Option<Value> {
    let entry = catalog_entry(font_id)?;
    let bytes = font_bytes(font_id)?;
    let digest = format!("{:x}", Sha256::digest(bytes));
    if entry["sha256"].as_str()? != digest || entry["bytes"].as_u64()? != bytes.len() as u64 {
        return None;
    }
    let notice = font_notice(font_id)?;
    Some(Value::Object(Map::from_iter([
        (
            "path".into(),
            Value::String(format!("assets/{asset_name}.ttf")),
        ),
        ("kind".into(), Value::String("font".into())),
        ("sha256".into(), Value::String(digest)),
        ("bytes".into(), Value::from(bytes.len() as u64)),
        ("author".into(), entry["author"].clone()),
        ("license".into(), entry["license"].clone()),
        ("notice".into(), Value::String(notice.to_owned())),
    ])))
}

#[must_use]
pub fn bytes(font_id: &str) -> Option<&'static [u8]> {
    font_bytes(font_id)
}

fn catalog_entry(font_id: &str) -> Option<Value> {
    let catalog: Value = serde_json::from_str(CATALOG_JSON).ok()?;
    catalog["fonts"]
        .as_array()?
        .iter()
        .find(|entry| entry["id"].as_str() == Some(font_id))
        .cloned()
}

fn font_bytes(font_id: &str) -> Option<&'static [u8]> {
    match font_id {
        "inter" => Some(include_bytes!("../../../src/lumi/font_data/inter.ttf")),
        "roboto" => Some(include_bytes!("../../../src/lumi/font_data/roboto.ttf")),
        "opensans" => Some(include_bytes!("../../../src/lumi/font_data/opensans.ttf")),
        "jetbrainsmono" => Some(include_bytes!(
            "../../../src/lumi/font_data/jetbrainsmono.ttf"
        )),
        "firacode" => Some(include_bytes!("../../../src/lumi/font_data/firacode.ttf")),
        "ibmplexmono" => Some(include_bytes!(
            "../../../src/lumi/font_data/ibmplexmono.ttf"
        )),
        "sourcecodepro" => Some(include_bytes!(
            "../../../src/lumi/font_data/sourcecodepro.ttf"
        )),
        "robotomono" => Some(include_bytes!("../../../src/lumi/font_data/robotomono.ttf")),
        "atkinsonhyperlegible" => Some(include_bytes!(
            "../../../src/lumi/font_data/atkinsonhyperlegible.ttf"
        )),
        "spacegrotesk" => Some(include_bytes!(
            "../../../src/lumi/font_data/spacegrotesk.ttf"
        )),
        "orbitron" => Some(include_bytes!("../../../src/lumi/font_data/orbitron.ttf")),
        "oxanium" => Some(include_bytes!("../../../src/lumi/font_data/oxanium.ttf")),
        _ => None,
    }
}

fn font_notice(font_id: &str) -> Option<&'static str> {
    match font_id {
        "inter" => Some(include_str!("../../../src/lumi/font_data/inter-OFL.txt")),
        "roboto" => Some(include_str!("../../../src/lumi/font_data/roboto-OFL.txt")),
        "opensans" => Some(include_str!("../../../src/lumi/font_data/opensans-OFL.txt")),
        "jetbrainsmono" => Some(include_str!(
            "../../../src/lumi/font_data/jetbrainsmono-OFL.txt"
        )),
        "firacode" => Some(include_str!("../../../src/lumi/font_data/firacode-OFL.txt")),
        "ibmplexmono" => Some(include_str!(
            "../../../src/lumi/font_data/ibmplexmono-OFL.txt"
        )),
        "sourcecodepro" => Some(include_str!(
            "../../../src/lumi/font_data/sourcecodepro-OFL.txt"
        )),
        "robotomono" => Some(include_str!(
            "../../../src/lumi/font_data/robotomono-OFL.txt"
        )),
        "atkinsonhyperlegible" => Some(include_str!(
            "../../../src/lumi/font_data/atkinsonhyperlegible-OFL.txt"
        )),
        "spacegrotesk" => Some(include_str!(
            "../../../src/lumi/font_data/spacegrotesk-OFL.txt"
        )),
        "orbitron" => Some(include_str!("../../../src/lumi/font_data/orbitron-OFL.txt")),
        "oxanium" => Some(include_str!("../../../src/lumi/font_data/oxanium-OFL.txt")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_catalog_fonts_match_embedded_bytes_and_notices() {
        let catalog: Value = serde_json::from_str(CATALOG_JSON).unwrap();
        let fonts = catalog["fonts"].as_array().unwrap();
        assert_eq!(fonts.len(), 12);
        for font in fonts {
            let id = font["id"].as_str().unwrap();
            let description = asset_description(id, &format!("lumi-{id}")).unwrap();
            assert_eq!(description["sha256"], font["sha256"]);
            assert_eq!(description["bytes"], font["bytes"]);
            assert!(
                description["notice"]
                    .as_str()
                    .unwrap()
                    .contains("SIL Open Font License, Version 1.1")
            );
        }
    }
}
