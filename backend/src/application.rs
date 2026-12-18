//! Settings and activity projection. External responses are reduced to opt-in fields.
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Settings {
    pub project: bool,
    pub version: bool,
    pub count: bool,
    pub custom: String,
}

impl Settings {
    pub fn checked(mut self) -> Option<Self> {
        if self.custom.chars().count() > 128 {
            return None;
        }
        self.custom = normalize_text(&self.custom);
        Some(self)
    }

    pub fn load(root: &Path) -> Self {
        let mut bytes = Vec::new();
        File::open(root.join("settings.json"))
            .and_then(|file| file.take(2049).read_to_end(&mut bytes))
            .ok()
            .filter(|size| *size <= 2048)
            .and_then(|_| serde_json::from_slice::<Settings>(&bytes).ok())
            .and_then(Settings::checked)
            .unwrap_or_default()
    }

    pub fn save(&self, root: &Path) -> io::Result<()> {
        fs::create_dir_all(root)?;
        let staging = root.join(format!(".settings-{}.tmp", std::process::id()));
        let mut file = File::create_new(&staging)?;
        let result = (|| {
            file.write_all(&serde_json::to_vec(self)?)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&staging, root.join("settings.json"))
        })();
        if result.is_err() {
            let _ = fs::remove_file(staging);
        }
        result
    }

    pub fn needs_project(&self) -> bool {
        self.project || self.version
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct Activity {
    #[serde(rename = "type")]
    pub kind: u8,
    pub details: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Project {
    display_name: Option<String>,
    unity_version: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Observation {
    pub editor_count: u32,
    pub current_session: Option<Session>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Session {
    pub project_id: String,
}

pub(crate) fn activity(settings: &Settings, project: Option<&Project>, count: u32) -> Activity {
    let details = if settings.custom.is_empty() {
        "Editing in Unity".to_owned()
    } else {
        settings.custom.clone()
    };
    let mut summary = Vec::new();
    if settings.project
        && let Some(name) = project.and_then(|project| project.display_name.as_deref())
    {
        summary.push(normalize_text(name));
    }
    if settings.version
        && let Some(version) = project.and_then(|project| project.unity_version.as_deref())
    {
        summary.push(format!("Unity {version}"));
    }
    if settings.count {
        summary.push(if count == 1 {
            "1 editor".to_owned()
        } else {
            format!("{count} editors")
        });
    }
    let state = normalize_text(&summary.join(" • "));
    Activity {
        kind: 0,
        details,
        state: (!state.is_empty()).then_some(state),
    }
}

fn normalize_text(text: &str) -> String {
    text.trim()
        .chars()
        .filter(|character| !character.is_control())
        .take(128)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn privacy_defaults_render_only_generic_unity_and_opt_ins_are_bounded() {
        let project: Project = serde_json::from_value(serde_json::json!({
            "projectId":"private-id", "rootPath":"private-path",
            "displayName":"Synthetic project", "unityVersion":"2022.3.22f1"
        }))
        .expect("project");
        let defaults = Settings::default();
        assert!(!defaults.needs_project());
        assert_eq!(activity(&defaults, Some(&project), 3).state, None);
        let settings = Settings {
            count: true,
            version: true,
            ..Settings::default()
        };
        let rendered = activity(&settings, Some(&project), 3);
        assert_eq!(rendered.details, "Editing in Unity");
        assert_eq!(
            rendered.state.as_deref(),
            Some("Unity 2022.3.22f1 • 3 editors")
        );
        assert_eq!(normalize_text(&"界".repeat(130)).chars().count(), 128);
        assert!(
            Settings {
                custom: "界".repeat(129),
                ..settings
            }
            .checked()
            .is_none()
        );
    }
}
