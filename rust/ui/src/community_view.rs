//! Explicit community browsing never applies a Face on selection.
use egui::TextureHandle;
use serde_json::Value;

pub struct Community {
    pub open: bool,
    pub import_revision: u64,
    selected: Option<String>,
    previewed: Option<(String, String)>,
}
#[derive(Debug, PartialEq)]
pub enum Action {
    Refresh,
    Preview(String),
    Import(String, bool),
}
impl Community {
    #[must_use]
    pub fn new(import_revision: u64) -> Self {
        Self {
            open: true,
            import_revision,
            selected: None,
            previewed: None,
        }
    }
    pub fn show(
        &mut self,
        context: &egui::Context,
        record: &Value,
        message: &str,
        texture: Option<&TextureHandle>,
        busy: bool,
        importing: bool,
    ) -> Vec<Action> {
        let mut open = self.open;
        let mut actions = Vec::new();
        egui::Window::new("Community Faces").open(&mut open).default_size([760.0,540.0]).vscroll(true).show(context,|ui| {
            ui.label("Curated Faces contributed through the Lumi repository. Previewing keeps your library unchanged; import adds a local copy.");
            let entries: Vec<_> = record["index"]["faces"].as_array().into_iter().flatten().collect();
            if !entries.iter().any(|entry| entry["id"].as_str()==self.selected.as_deref()) {
                self.selected = entries.first().and_then(|entry|entry["id"].as_str()).map(str::to_owned);
            }
            ui.columns(2,|columns| {
                egui::ScrollArea::vertical().id_salt("community-entries").max_height(300.0).show(&mut columns[0],|ui| {
                    for entry in &entries {
                        let Some(id) = entry["id"].as_str() else { continue; };
                        if ui.selectable_label(self.selected.as_deref()==Some(id),entry["name"].as_str().unwrap_or(id)).clicked() { self.selected = Some(id.into()); }
                    }
                });
                if let Some(entry) = entries.iter().find(|entry|entry["id"].as_str()==self.selected.as_deref()) {
                    let ui = &mut columns[1];
                    if let Some(texture) = texture { ui.add(egui::Image::new((texture.id(),egui::vec2(256.0,256.0))).corner_radius(128)); }
                    else { ui.spinner(); }
                    ui.heading(entry["name"].as_str().unwrap_or(""));
                    ui.label(entry["description"].as_str().unwrap_or(""));
                    ui.label(format!("{} · {}",entry["author"].as_str().unwrap_or(""),entry["license"].as_str().unwrap_or("")));
                }
            });
            ui.label(message);
            ui.horizontal(|ui| {
                if ui.add_enabled(!busy,egui::Button::new("Refresh catalog")).clicked() { actions.push(Action::Refresh); }
                for (label,apply) in [("Import",false),("Import and apply",true)] {
                    if ui.add_enabled(!busy && self.selected.is_some(),egui::Button::new(label)).clicked() && let Some(id) = &self.selected { actions.push(Action::Import(id.clone(),apply)); }
                }
                if busy { ui.spinner(); }
            });
            if importing { ui.label("Finishing the accepted import…"); }
        });
        self.open = open || importing;
        if let Some(id) = &self.selected {
            let key = (record["revision"].as_str().unwrap_or("").into(), id.clone());
            if self.previewed.as_ref() != Some(&key) {
                self.previewed = Some(key);
                actions.push(Action::Preview(id.clone()));
            }
        }
        actions
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn opening_and_selecting_a_catalog_only_requests_a_preview() {
        let record = lumi_community::Record::bundled().unwrap().as_value();
        let mut browser = Community::new(0);
        let context = egui::Context::default();
        let mut actions = Vec::new();
        let _ = context.run(egui::RawInput::default(), |context| {
            actions = browser.show(
                context,
                &record,
                "Bundled offline catalog",
                None,
                false,
                false,
            );
        });
        assert_eq!(actions, vec![Action::Preview("focus-clock".into())]);
        browser.selected = Some("warm-telemetry".into());
        let _ = context.run(egui::RawInput::default(), |context| {
            actions = browser.show(
                context,
                &record,
                "Bundled offline catalog",
                None,
                false,
                false,
            );
        });
        assert_eq!(actions, vec![Action::Preview("warm-telemetry".into())]);
        let _ = context.run(egui::RawInput::default(), |context| {
            actions = browser.show(
                context,
                &record,
                "Bundled offline catalog",
                None,
                false,
                false,
            );
        });
        assert_eq!(actions.len(), 0);
    }
}
