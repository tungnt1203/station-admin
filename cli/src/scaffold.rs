//! Scaffolds for the declarations used alongside a generated resource.

use std::{collections::HashMap, fs::OpenOptions, io::Write};

use crate::{project::Project, resource::humanize};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Action,
    Filter,
    Scope,
    Card,
    Dashboard,
    Page,
}

impl Kind {
    pub fn parse(command: &str) -> Option<Self> {
        match command {
            "action" => Some(Self::Action),
            "filter" => Some(Self::Filter),
            "scope" => Some(Self::Scope),
            "card" => Some(Self::Card),
            "dashboard" => Some(Self::Dashboard),
            "page" => Some(Self::Page),
            _ => None,
        }
    }

    fn resource_level(self) -> bool {
        matches!(self, Self::Action | Self::Filter | Self::Scope)
    }

    fn code(self, key: &str) -> String {
        let label = humanize(key);
        match self {
            Self::Action => format!(
                r#"use station::CustomAction;

pub fn action() -> CustomAction {{
    CustomAction::new("{key}", "{label}", |_, ids| async move {{
        // Run the operation on the selected ids.
        Ok(ids.len().to_string())
    }}).confirm()
}}
"#
            ),
            Self::Filter => format!(
                r#"use sea_orm::Condition;
use station::CustomFilter;

pub fn filter() -> CustomFilter {{
    CustomFilter::text("{key}", "{label}", |_value| {{
        // Add a condition using _value as a bound value.
        Condition::all()
    }})
}}
"#
            ),
            Self::Scope => format!(
                r#"use sea_orm::Condition;
use station::Resource;

pub fn register(resource: Resource) -> Resource {{
    // Replace this with the condition for this scope.
    resource.scope("{key}", "{label}", Condition::all)
}}
"#
            ),
            Self::Card => format!(
                r#"use station::Card;

pub fn card() -> Card {{
    Card::value("{key}", "{label}", |_ctx| async {{
        // Load the metric with _ctx.db.
        Ok(0)
    }})
}}
"#
            ),
            Self::Dashboard => format!(
                r#"use station::{{Card, Station}};

pub fn register(station: Station) -> Station {{
    station.card(Card::value("{key}_overview", "{label}", |_ctx| async {{
        // Load the metric with _ctx.db, then add more cards to the station.
        Ok(0)
    }}))
}}
"#
            ),
            Self::Page => format!(
                r##"use station::{{Page, Station}};

pub fn register(station: Station) -> Station {{
    station
        .page(Page::new("{key}", "{label}"))
        .script(r#"station.page('{key}', {{
    render(element, data) {{
        // Render the data returned by Page::load.
        element.textContent = data == null ? '' : JSON.stringify(data);
    }}
}});"#)
}}
"##
            ),
        }
    }

    fn registration(self, module: &str) -> String {
        match self {
            Self::Action => format!(".action(super::{module}::action())"),
            Self::Filter => format!(".filter(super::{module}::filter())"),
            Self::Card => format!(".card({module}::card())"),
            Self::Scope => format!("super::{module}::register(resource)"),
            Self::Dashboard | Self::Page => format!("{module}::register(station)"),
        }
    }
}

fn messages(locale: &str) -> HashMap<String, String> {
    let language = locale.split(['-', '_', '.']).next().unwrap_or_default();
    let source = if language == "vi" {
        include_str!("../../locales/vi.yml")
    } else {
        include_str!("../../locales/en.yml")
    };
    // The full catalogs contain nested maps, so deserialize only this section.
    #[derive(serde::Deserialize)]
    struct Catalog {
        cli_scaffold: HashMap<String, String>,
    }
    serde_yaml_ng::from_str::<Catalog>(source)
        .expect("bundled CLI catalog")
        .cli_scaffold
}

/// The messages of the generators, in the language of the user.
pub struct Words(HashMap<String, String>);

impl Words {
    pub fn current() -> Self {
        Self(current_messages())
    }

    /// The message `key`, with `%{name}` replaced.
    pub fn t(&self, key: &str, values: &[(&str, &str)]) -> String {
        let mut text = self.0.get(key).cloned().unwrap_or_else(|| key.to_string());
        for (name, value) in values {
            text = text.replace(&format!("%{{{name}}}"), value);
        }
        text
    }
}

fn current_messages() -> HashMap<String, String> {
    let locale = std::env::var("STATION_LOCALE")
        .or_else(|_| std::env::var("LANG"))
        .unwrap_or_default();
    messages(&locale)
}

pub fn help() -> String {
    current_messages()["usage"].clone()
}

fn plain_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes.next().is_some_and(|c| c.is_ascii_lowercase())
        && bytes.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
}

pub fn run(project: &Project, command: &str, args: &[&str]) -> Result<(), String> {
    generate(project, command, args, &current_messages())
}

fn generate(
    project: &Project,
    command: &str,
    args: &[&str],
    words: &HashMap<String, String>,
) -> Result<(), String> {
    let kind = Kind::parse(command).expect("known command");
    let (name, resource) = match (kind.resource_level(), args) {
        (true, [name, "--resource", resource]) => (*name, Some(*resource)),
        (false, [name]) => (*name, None),
        _ => return Err(words["usage"].clone()),
    };
    if !plain_name(name) || resource.is_some_and(|name| !plain_name(name)) {
        return Err(words["invalid_name"].clone());
    }
    if !project.has("src/admin/mod.rs") {
        return Err(words["install_first"].clone());
    }
    if let Some(resource) = resource {
        let file = format!("src/admin/{resource}.rs");
        if !project.root.join(&file).is_file() {
            return Err(words["missing_resource"].replace("%{file}", &file));
        }
    }
    let module = match resource {
        Some(resource) => format!("{resource}_{command}_{name}"),
        None => format!("{command}_{name}"),
    };
    let path = format!("src/admin/{module}.rs");
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(project.root.join(&path))
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::AlreadyExists {
                words["exists"].replace("%{file}", &path)
            } else {
                format!("{path}: {error}")
            }
        })?;
    if let Err(error) = file.write_all(kind.code(name).as_bytes()) {
        drop(file);
        let _ = std::fs::remove_file(project.root.join(&path));
        return Err(format!("{path}: {error}"));
    }
    project.format(&path);
    println!("{}", words["created"].replace("%{file}", &path));
    println!("{}", words["module"]);
    println!("  mod {module};");
    let target = resource.map_or_else(
        || "src/admin/mod.rs".to_owned(),
        |resource| format!("src/admin/{resource}.rs"),
    );
    let instruction = match kind {
        Kind::Scope => "register_resource",
        Kind::Dashboard | Kind::Page => "register_station",
        _ => "register_builder",
    };
    println!("{}", words[instruction].replace("%{file}", &target));
    println!("  {}", kind.registration(&module));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn scaffold_files_parse_for_all_six_commands() {
        for command in ["action", "filter", "scope", "card", "dashboard", "page"] {
            let kind = Kind::parse(command).unwrap();
            let code = kind.code("order_items");
            syn::parse_file(&code).unwrap_or_else(|error| panic!("{command}: {error}\n{code}"));
            assert!(code.contains("Order items"), "{code}");
        }
    }

    #[test]
    fn scaffold_catalogs_have_the_same_keys() {
        let english = messages("en_US.UTF-8");
        let vietnamese = messages("vi_VN.UTF-8");
        assert!(english.keys().all(|key| vietnamese.contains_key(key)));
        assert_eq!(english.len(), vietnamese.len());
        assert_ne!(english["created"], vietnamese["created"]);
    }

    #[test]
    fn generator_checks_inputs_and_preserves_existing_files() {
        let root = std::env::temp_dir().join(format!("station-scaffold-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let project = Project { root: root.clone() };
        let words = messages("en");
        assert_eq!(
            generate(&project, "page", &["reports"], &words),
            Err(words["install_first"].clone())
        );
        fs::create_dir_all(root.join("src/admin")).unwrap();
        fs::write(root.join("src/admin/mod.rs"), "// Keep this").unwrap();
        assert_eq!(
            generate(&project, "page", &["../outside"], &words),
            Err(words["invalid_name"].clone())
        );
        assert!(generate(
            &project,
            "filter",
            &["recent", "--resource", "missing"],
            &words
        )
        .unwrap_err()
        .contains("missing.rs"));
        fs::write(root.join("src/admin/products.rs"), "// products").unwrap();
        generate(
            &project,
            "action",
            &["publish", "--resource", "products"],
            &words,
        )
        .unwrap();
        let file = root.join("src/admin/products_action_publish.rs");
        assert!(fs::read_to_string(&file)
            .unwrap()
            .contains("CustomAction::new"));
        fs::write(&file, "// Already written").unwrap();
        assert!(generate(
            &project,
            "action",
            &["publish", "--resource", "products"],
            &words
        )
        .unwrap_err()
        .contains("already exists"));
        assert_eq!(fs::read_to_string(file).unwrap(), "// Already written");
        assert_eq!(
            fs::read_to_string(root.join("src/admin/mod.rs")).unwrap(),
            "// Keep this"
        );
        fs::remove_dir_all(root).unwrap();
    }
}
