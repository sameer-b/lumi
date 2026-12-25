//! Read-only setup reports and explicit navigation/reconnect actions.
use egui::Color32;
use serde_json::Value;

#[derive(Default)]
pub struct Setup {
    requested: bool,
}
#[derive(Debug, PartialEq)]
pub enum Action {
    Refresh,
    Reconnect,
    Faces,
}
impl Setup {
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        report: &Value,
        status: &Value,
        busy: bool,
        connecting: bool,
    ) -> Vec<Action> {
        let mut actions = Vec::new();
        ui.heading("Set up Lumi");
        ui.label("Connect your round LCD panel, then choose a Face or load media. These checks inspect the installation, service health, and USB permissions.");
        if report.is_null() {
            ui.spinner();
            ui.label("Checking your setup…");
            if !self.requested && !busy {
                self.requested = true;
                actions.push(Action::Refresh);
            }
        } else {
            let checks: Vec<_> = report["checks"].as_array().into_iter().flatten().collect();
            let errors = checks
                .iter()
                .filter(|check| check["status"] == "error")
                .count();
            let warnings = checks
                .iter()
                .filter(|check| check["status"] == "warning")
                .count();
            ui.label(if errors > 0 {
                format!(
                    "{errors} setup issue(s) need attention. Follow the steps below, then refresh."
                )
            } else if warnings > 0 {
                format!("Required components are ready. Review {warnings} warning(s) below.")
            } else {
                "Setup checks passed. Open Faces to choose your display.".into()
            });
            egui::ScrollArea::vertical()
                .id_salt("setup-results")
                .max_height(400.0)
                .show(ui, |ui| {
                    egui::Grid::new("setup-checks")
                        .striped(true)
                        .show(ui, |ui| {
                            ui.strong("Status");
                            ui.strong("Check");
                            ui.strong("Details and next steps");
                            ui.end_row();
                            for check in checks {
                                let state = check["status"].as_str().unwrap_or("warning");
                                let color = match state {
                                    "error" => Color32::LIGHT_RED,
                                    "ok" => Color32::LIGHT_GREEN,
                                    _ => Color32::YELLOW,
                                };
                                ui.colored_label(color, state.to_uppercase());
                                ui.label(check["name"].as_str().unwrap_or(""));
                                ui.vertical(|ui| {
                                    ui.label(check["message"].as_str().unwrap_or(""));
                                    if let Some(remedy) =
                                        check["remedy"].as_str().filter(|text| !text.is_empty())
                                    {
                                        ui.label(remedy);
                                    }
                                });
                                ui.end_row();
                            }
                        });
                });
        }
        ui.label(format!(
            "Panel service: {} ({})",
            status["info"].as_str().unwrap_or("Not connected"),
            status["state"].as_str().unwrap_or("unavailable")
        ));
        ui.label("Install or repair Lumi using your package manager or a verified Lumi download, then reconnect the panel. For connection problems, inspect journalctl --user -u lumi. Sample Face previews work without a panel. Review the report before sharing device paths.");
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!busy, egui::Button::new("Refresh checks"))
                .clicked()
                && !actions.contains(&Action::Refresh)
            {
                actions.push(Action::Refresh);
            }
            if ui
                .add_enabled(!report.is_null() && !busy, egui::Button::new("Copy report"))
                .clicked()
                && let Ok(text) = serde_json::to_string_pretty(report)
            {
                ui.ctx().copy_text(text);
            }
            if ui
                .add_enabled(!connecting, egui::Button::new("Reconnect panel"))
                .clicked()
            {
                actions.push(Action::Reconnect);
            }
            if ui.button("Open Faces").clicked() {
                actions.push(Action::Faces);
            }
        });
        actions
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn setup_auto_checks_once_and_never_reconnects_or_navigates_without_an_action() {
        let context = egui::Context::default();
        let mut page = Setup::default();
        let mut actions = Vec::new();
        let draw = |page: &mut Setup, report: &Value, busy| {
            let mut actions = Vec::new();
            let _ = context.run(egui::RawInput::default(), |context| {
                egui::CentralPanel::default().show(context, |ui| {
                    actions = page.show(ui, report, &json!({"state":"disconnected"}), busy, false);
                });
            });
            actions
        };
        assert_eq!(draw(&mut page, &Value::Null, true).len(), 0);
        actions.extend(draw(&mut page, &Value::Null, false));
        assert_eq!(actions, vec![Action::Refresh]);
        assert_eq!(draw(&mut page, &Value::Null, false).len(), 0);
        let report = json!({"schema_version":1,"ok":false,"checks":[{"name":"panel","status":"error","message":"Access denied","remedy":"Check USB rules"}]});
        assert_eq!(draw(&mut page, &report, false).len(), 0);
        assert!(!actions.contains(&Action::Reconnect));
        assert!(!actions.contains(&Action::Faces));
    }
}
