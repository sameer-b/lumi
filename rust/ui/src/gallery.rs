//! Gallery search and organization matching the existing desktop's predicates.
use lumi_face_core::{
    FaceDocument,
    library::{Catalog, FaceLibrary},
};
use lumi_settings::gallery::search_key;
use serde_json::Value;

pub struct Row {
    pub id: String,
    pub definition: FaceDocument,
    pub options: Value,
    pub categories: Vec<String>,
    search: String,
}

#[derive(Default)]
pub struct Filter {
    pub query: String,
    pub category: String,
    pub favorites_only: bool,
    pub tag: String,
}

pub struct Gallery {
    pub rows: Vec<Row>,
    pub warnings: Vec<String>,
    pub organization: Value,
    pub selected: Option<String>,
    pub filter: Filter,
}

impl Gallery {
    #[must_use]
    pub fn load(library: &FaceLibrary, overlay: &Value, organization: Value) -> Self {
        Self::from_catalog(library.catalog(), overlay, organization)
    }

    /// Restore an owned worker snapshot without reading the filesystem on the UI thread.
    ///
    /// # Errors
    /// Returns malformed snapshot errors; invalid Faces are reported as catalog warnings.
    pub fn from_snapshot(snapshot: &Value) -> Result<Self, String> {
        let faces = snapshot["faces"]
            .as_object()
            .ok_or("Invalid gallery snapshot.")?;
        let mut catalog = Catalog {
            errors: snapshot["errors"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect(),
            ..Catalog::default()
        };
        for (id, value) in faces {
            match FaceDocument::from_value(value.clone()) {
                Ok(document) => {
                    catalog.faces.insert(id.clone(), document);
                }
                Err(error) => catalog.errors.push(format!("{id}: {error}")),
            }
        }
        Ok(Self::from_catalog(
            catalog,
            &snapshot["overlay"],
            snapshot["organization"].clone(),
        ))
    }

    #[must_use]
    pub fn from_catalog(catalog: Catalog, overlay: &Value, organization: Value) -> Self {
        let mut warnings = catalog.errors;
        let mut rows = Vec::new();
        for (id, definition) in catalog.faces {
            let options = match definition.normalized_options(overlay["face_options"].get(&id)) {
                Ok(options) => options,
                Err(error) => {
                    warnings.push(format!("{id}: {error}"));
                    let Ok(defaults) = definition.normalized_options(None) else {
                        continue;
                    };
                    defaults
                }
            };
            let widgets = match definition.expanded_widgets() {
                Ok(widgets) => widgets,
                Err(error) => {
                    warnings.push(format!("{id}: {error}"));
                    continue;
                }
            };
            let mut categories = vec![id.split(':').next().unwrap_or_default().into()];
            let roles: Vec<_> = widgets
                .iter()
                .filter_map(|widget| widget["data"].as_str())
                .collect();
            if roles.iter().any(|key| {
                key.starts_with("cpu.") || key.starts_with("gpu.") || key.starts_with("mem.")
            }) {
                categories.push("performance".into());
            } else if roles.iter().any(|key| key.starts_with("clock.")) {
                categories.push("clock".into());
            }
            let value = definition.as_value();
            let text = ["name", "description", "author"]
                .map(|field| value[field].as_str().unwrap_or_default())
                .join(" ");
            rows.push(Row {
                id,
                definition,
                options,
                categories,
                search: search_key(&text),
            });
        }
        let mut gallery = Self {
            rows,
            warnings,
            organization,
            selected: overlay["face"]["id"].as_str().map(str::to_owned),
            filter: Filter::default(),
        };
        gallery.reconcile_selection();
        gallery
    }

    #[must_use]
    pub fn visible(&self) -> Vec<usize> {
        let query = search_key(&self.filter.query);
        let terms: Vec<_> = query
            .split(|ch: char| ch.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&ch))
            .filter(|term| !term.is_empty())
            .collect();
        self.rows
            .iter()
            .enumerate()
            .filter_map(|(index, row)| {
                let favorite = self.organization["favorites"]
                    .as_array()
                    .is_some_and(|items| items.iter().any(|id| id == &row.id));
                let tag = self.organization["tags"][&row.id]
                    .as_array()
                    .is_some_and(|items| items.iter().any(|tag| tag == &self.filter.tag));
                ((!self.filter.favorites_only || favorite)
                    && (self.filter.tag.is_empty() || tag)
                    && (self.filter.category.is_empty()
                        || self.filter.category == "all"
                        || row.categories.contains(&self.filter.category))
                    && terms.iter().all(|term| row.search.contains(term)))
                .then_some(index)
            })
            .collect()
    }

    pub fn reconcile_selection(&mut self) {
        let visible = self.visible();
        if !visible
            .iter()
            .any(|index| Some(&self.rows[*index].id) == self.selected.as_ref())
        {
            self.selected = visible.first().map(|index| self.rows[*index].id.clone());
        }
    }

    #[must_use]
    pub fn selected_row(&self) -> Option<&Row> {
        self.rows
            .iter()
            .find(|row| Some(&row.id) == self.selected.as_ref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn gallery_keeps_category_precedence_favorites_tags_and_visible_selection() {
        let directory = tempfile::tempdir().unwrap();
        let library = FaceLibrary::new(
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../src/lumi/face_data"),
            directory.path().join("faces"),
        );
        let mut gallery = Gallery::load(
            &library,
            &json!({"face":{"id":"builtin:telemetry"}}),
            json!({"favorites":["builtin:telemetry"],"tags":{"builtin:telemetry":["rgb"]}}),
        );
        assert_eq!(gallery.rows.len(), 17);
        gallery.filter.favorites_only = true;
        assert_eq!(gallery.visible().len(), 1);
        gallery.filter.tag = "rgb".into();
        gallery.filter.category = "performance".into();
        assert_eq!(gallery.visible().len(), 1);
        gallery.filter.category = "clock".into();
        assert_eq!(gallery.visible().len(), 0);
        gallery.reconcile_selection();
        assert!(gallery.selected.is_none());
        gallery.filter = Filter {
            query: "TELEMETRY".into(),
            ..Filter::default()
        };
        gallery.reconcile_selection();
        assert!(
            gallery
                .visible()
                .iter()
                .any(|index| gallery.rows[*index].id == "builtin:telemetry")
        );
        assert_eq!(
            gallery.selected.as_ref(),
            gallery
                .visible()
                .first()
                .map(|index| &gallery.rows[*index].id)
        );
    }
}
