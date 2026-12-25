//! Bounded palette/variable editor. Invalid entries preserve the draft and model.
use super::Editor;
use serde_json::{Map, Value, json};

pub(super) struct Named {
    field: &'static str,
    rows: Vec<Row>,
    next: u64,
    error: Option<String>,
    open: bool,
}
struct Row {
    id: u64,
    name: String,
    value: String,
    numeric: bool,
}
impl Named {
    pub(super) fn new(field: &'static str, values: &Value) -> Self {
        let rows: Vec<_> = values
            .as_object()
            .into_iter()
            .flatten()
            .enumerate()
            .map(|(index, (name, value))| Row {
                id: u64::try_from(index).unwrap_or_default(),
                name: name.clone(),
                value: value
                    .as_str()
                    .map_or_else(|| value.to_string(), str::to_owned),
                numeric: value.is_number(),
            })
            .collect();
        Self {
            field,
            next: u64::try_from(rows.len()).unwrap_or_default(),
            rows,
            error: None,
            open: true,
        }
    }
    fn values(&self) -> Result<Value, String> {
        let mut values = Map::new();
        for row in &self.rows {
            let name = row.name.trim();
            if values.contains_key(name) {
                return Err("Names must be unique.".into());
            }
            let value = if row.numeric && self.field == "variables" {
                let number: Value =
                    serde_json::from_str(&row.value).map_err(|_| "Enter a finite number.")?;
                if !number.is_number() {
                    return Err("Enter a finite number.".into());
                }
                number
            } else {
                json!(row.value)
            };
            values.insert(name.into(), value);
        }
        Ok(Value::Object(values))
    }
    fn show(&mut self, context: &egui::Context, busy: bool) -> Option<Value> {
        let mut open = self.open;
        let mut accepted = None;
        egui::Window::new(if self.field == "palette" { "Palette" } else { "Variables" }).open(&mut open).default_width(640.0).show(context,|ui| {
            ui.label("Names use lowercase letters, digits and hyphens. Reference $palette.name, $variable.name, or ${name} in text.");
            ui.add_enabled_ui(!busy, |ui| {
                let mut remove = None;
                for (index,row) in self.rows.iter_mut().enumerate() {
                    ui.push_id(row.id,|ui| { ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut row.name).char_limit(32).desired_width(120.0));
                        ui.add(egui::TextEdit::singleline(&mut row.value).char_limit(120).desired_width(180.0));
                        if self.field == "variables" { ui.checkbox(&mut row.numeric,"Number"); }
                        else {
                            let mut value = json!({"color":row.value});
                            crate::view::color_picker(ui,&mut value,"color","","#FFFFFF");
                            row.value = value["color"].as_str().unwrap_or("").into();
                        }
                        if ui.button("Remove").clicked() { remove = Some(index); }
                    }); });
                }
                if let Some(index) = remove { self.rows.remove(index); }
                if ui.add_enabled(self.rows.len()<16,egui::Button::new("Add entry")).clicked() {
                    self.rows.push(Row { id:self.next,name:String::new(),value:if self.field == "palette" {"#FFFFFF".into()} else {String::new()},numeric:false });
                    self.next += 1;
                }
                if ui.button("Update values").clicked() {
                    match self.values() { Ok(values) => accepted = Some(values), Err(error) => self.error = Some(error) }
                }
            });
            if let Some(error) = &self.error { ui.colored_label(egui::Color32::LIGHT_RED,error); }
        });
        self.open = open;
        accepted
    }
}
impl Editor {
    pub(super) fn show_named(&mut self, context: &egui::Context, busy: bool) {
        if !self.open {
            self.named = None;
            return;
        }
        let Some(mut dialog) = self.named.take() else {
            return;
        };
        if let Some(values) = dialog.show(context, busy) {
            match self.model.set_named(dialog.field, &values) {
                Ok(()) => {
                    dialog.open = false;
                    self.changed = true;
                    self.sync_properties();
                }
                Err(error) => dialog.error = Some(error.to_string()),
            }
        }
        if dialog.open {
            self.named = Some(dialog);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn variable_drafts_reject_duplicate_names_and_nonfinite_numbers_without_losing_rows() {
        let mut dialog = Named::new("variables", &json!({"count":4,"label":"123"}));
        assert_eq!(dialog.values().unwrap(), json!({"count":4,"label":"123"}));
        dialog.rows.push(Row {
            id: 2,
            name: "count".into(),
            value: "5".into(),
            numeric: true,
        });
        assert!(dialog.values().unwrap_err().contains("unique"));
        assert_eq!(dialog.rows.len(), 3);
        dialog.rows[2].name = "extra".into();
        dialog.rows[2].value = "NaN".into();
        assert!(dialog.values().unwrap_err().contains("finite"));
        dialog.rows[2].value = "1e999".into();
        assert!(dialog.values().is_err());
        dialog.rows[2].value = "-1.5".into();
        assert_eq!(dialog.values().unwrap()["extra"], -1.5);
    }
}
