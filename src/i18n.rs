//! Text shown by the panel, in the app's chosen language.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use icu_locale::{Direction, Locale, LocaleDirectionality};
use icu_plurals::{PluralCategory, PluralRules};
use loco_rs::{Error, Result};
use serde_yaml_ng::Value;

use crate::{Field, Resource};

const ENGLISH: &str = include_str!("../locales/en.yml");
const VIETNAMESE: &str = include_str!("../locales/vi.yml");
const ARABIC: &str = include_str!("../locales/ar.yml");
const HEBREW: &str = include_str!("../locales/he.yml");

const PLURAL_FORMS: [&str; 6] = ["zero", "one", "two", "few", "many", "other"];

pub(crate) fn direction(code: &str) -> &'static str {
    let rtl = code.parse::<Locale>().ok().is_some_and(|locale| {
        LocaleDirectionality::new_common().get(&locale.id) == Some(Direction::RightToLeft)
    });
    if rtl {
        "rtl"
    } else {
        "ltr"
    }
}

/// Flat `section.key` to text.
#[derive(Default)]
pub(crate) struct Messages(pub BTreeMap<String, String>, Option<PluralRules>);

impl Messages {
    /// Layers, later ones winning: English, the built-in translation for
    /// `locale`, the app's `{locale}.yml`, then its `*.{locale}.yml` files in
    /// name order.
    pub fn load(locale: &str, app_dir: &Path) -> Result<Self> {
        let parsed: Locale = locale.parse().map_err(|_| {
            let mut messages = Self::default();
            messages.merge(ENGLISH).expect("built-in English catalog");
            Error::Message(messages.t("errors.locale_code", &[("locale", &format!("{locale:?}"))]))
        })?;
        let language = parsed.id.language.as_str();
        let mut messages = Self(
            BTreeMap::new(),
            PluralRules::try_new_cardinal(parsed.clone().into()).ok(),
        );
        messages.merge(ENGLISH)?;
        let built_in = match language {
            "en" => true,
            "vi" => {
                messages.merge(VIETNAMESE)?;
                true
            }
            "ar" => {
                messages.merge(ARABIC)?;
                true
            }
            "he" => {
                messages.merge(HEBREW)?;
                true
            }
            _ => {
                messages.0.insert("language.name".into(), locale.into());
                false
            }
        };
        let mut files = if language == locale {
            Vec::new()
        } else {
            app_files(language, app_dir)?
        };
        files.extend(app_files(locale, app_dir)?);
        if files.is_empty() && !built_in {
            return Err(Error::Message(format!(
                "no translation for locale `{locale}`: create {}",
                app_dir.join(format!("{locale}.yml")).display()
            )));
        }
        for file in files {
            messages
                .merge(&std::fs::read_to_string(&file)?)
                .map_err(|e| Error::Message(format!("{}: {e}", file.display())))?;
        }
        Ok(messages)
    }

    fn get_or(&self, key: &str, fallback: &str) -> String {
        self.0.get(key).map_or(fallback, String::as_str).to_string()
    }

    /// `resources.{resource}.label`, else the label written in code.
    pub fn resource_label(&self, resource: &Resource) -> String {
        let key = format!("resources.{}.label", resource.name);
        self.get_or(&key, &resource.label)
    }

    pub(crate) fn resource_description(&self, resource: &Resource) -> Option<String> {
        let key = format!("resources.{}.description", resource.name);
        self.0
            .get(&key)
            .filter(|text| !text.trim().is_empty())
            .cloned()
            .or_else(|| resource.description.clone())
    }

    /// `resources.{resource}.empty_title` and `empty_text`, else what was
    /// written in code; `None` when the resource has no empty state of its own.
    pub fn empty_state(&self, resource: &Resource) -> Option<(String, Option<String>)> {
        let key = |part: &str| format!("resources.{}.{part}", resource.name);
        let written = resource.empty.as_ref();
        let title = self
            .0
            .get(&key("empty_title"))
            .cloned()
            .or_else(|| written.map(|(title, _)| title.clone()))?;
        let text = self
            .0
            .get(&key("empty_text"))
            .cloned()
            .or_else(|| written.and_then(|(_, text)| text.clone()));
        Some((title, text))
    }

    /// `groups.{group}`, else the name written in code.
    pub fn group_label(&self, group: &str) -> String {
        self.get_or(&format!("groups.{group}"), group)
    }

    /// `menu.{label}`, else the words written on a menu link.
    pub fn menu_label(&self, label: &str) -> String {
        self.get_or(&format!("menu.{label}"), label)
    }

    /// `cards.{key}`, else the label written in code.
    pub fn card_label(&self, key: &str, label: &str) -> String {
        self.get_or(&format!("cards.{key}"), label)
    }

    pub fn card_range(&self, card: &str, range: &str, label: &str) -> String {
        self.get_or(&format!("cards.{card}.ranges.{range}"), label)
    }

    /// `dashboards.{key}.ranges.{range}`, or `dashboard_ranges.{range}` on the
    /// front page, else the label written in code.
    pub fn dashboard_range(&self, dashboard: Option<&str>, range: &str, label: &str) -> String {
        match dashboard {
            Some(key) => self.get_or(&format!("dashboards.{key}.ranges.{range}"), label),
            None => self.get_or(&format!("dashboard_ranges.{range}"), label),
        }
    }

    pub fn dashboard_link(&self, dashboard: &str, label: &str) -> String {
        self.get_or(&format!("dashboards.{dashboard}.links.{label}"), label)
    }

    pub fn card_divider_label(&self, label: &str) -> String {
        self.get_or(&format!("card_dividers.{label}"), label)
    }

    pub fn card_header(&self, card: &str, key: &str, label: &str) -> String {
        self.get_or(&format!("card_headers.{card}.{key}"), label)
    }

    pub fn card_empty(&self, card: &str, written: Option<&str>) -> String {
        self.0
            .get(&format!("card_empty.{card}"))
            .cloned()
            .or_else(|| written.map(str::to_string))
            .unwrap_or_else(|| self.t("dashboard.empty_card", &[]))
    }

    /// `pages.{key}`, else the label written in code.
    pub fn page_label(&self, key: &str, label: &str) -> String {
        self.get_or(&format!("pages.{key}"), label)
    }

    /// `dashboards.{key}`, else the label written in code.
    pub fn dashboard_label(&self, key: &str, label: &str) -> String {
        self.get_or(&format!("dashboards.{key}"), label)
    }

    /// `dashboards.{key}.description`, else the text written in code.
    pub fn dashboard_description(&self, key: &str, text: &str) -> String {
        self.get_or(&format!("dashboards.{key}.description"), text)
    }

    pub fn breadcrumb_label(&self, key: &str, label: &str) -> String {
        self.get_or(&format!("breadcrumb_labels.{key}"), label)
    }

    /// `resources.{resource}.fields.{field}`, else the label written in code.
    pub fn field_label(&self, resource: &Resource, field: &Field) -> String {
        let key = format!("resources.{}.fields.{}", resource.name, field.key);
        if field.kind == crate::Kind::Preview && field.label.is_empty() {
            return self.get_or(&key, &self.t("preview.label", &[]));
        }
        if field.discovered {
            let fallback = self.get_or(&format!("discovered.{}", field.key), &field.label);
            return self.get_or(&key, &fallback);
        }
        self.get_or(&key, &field.label)
    }

    /// The label of `item`, one of the fields of the items of the repeater
    /// `list`: `resources.{resource}.fields.{list}.{item}`.
    pub fn item_label(&self, resource: &Resource, list: &Field, item: &Field) -> String {
        let key = format!(
            "resources.{}.fields.{}.{}",
            resource.name, list.key, item.key
        );
        self.get_or(&key, &item.label)
    }

    /// `resources.{resource}.sections.{label}`, else the name written in code.
    pub fn section_label(&self, resource: &Resource, label: &str) -> String {
        let path = format!("resources.{}.sections.{label}", resource.name);
        self.get_or(&path, label)
    }

    /// `resources.{resource}.actions.{key}`, else the label written in code.
    pub fn action_label(&self, resource: &Resource, key: &str, label: &str) -> String {
        let path = format!("resources.{}.actions.{key}", resource.name);
        self.get_or(&path, label)
    }

    /// `resources.{resource}.{section}.{key}`, else what's written in code.
    pub fn action_text(
        &self,
        resource: &Resource,
        section: &str,
        key: &str,
        written: &str,
    ) -> String {
        let path = format!("resources.{}.{section}.{key}", resource.name);
        self.get_or(&path, written)
    }

    /// `resources.{resource}.filters.{key}`, else the label written in code.
    pub fn filter_label(&self, resource: &Resource, key: &str, label: &str) -> String {
        let path = format!("resources.{}.filters.{key}", resource.name);
        self.get_or(&path, label)
    }

    /// `resources.{resource}.options.{key}.{value}`, else the label written in
    /// code.
    pub fn option_label(&self, resource: &Resource, key: &str, value: &str, label: &str) -> String {
        let path = format!("resources.{}.options.{key}.{value}", resource.name);
        self.get_or(&path, label)
    }

    /// `resources.{resource}.scopes.{key}`, else the label written in code.
    pub fn scope_label(&self, resource: &Resource, key: &str, label: &str) -> String {
        let path = format!("resources.{}.scopes.{key}", resource.name);
        self.get_or(&path, label)
    }

    /// A copy of `field` with its label and choices translated.
    pub fn field(&self, resource: &Resource, field: &Field) -> Field {
        let mut translated = field.clone();
        translated.label = self.field_label(resource, field);
        let text = |section: &str, written: &Option<String>| {
            let key = format!("resources.{}.{section}.{}", resource.name, field.key);
            self.0.get(&key).cloned().or_else(|| written.clone())
        };
        if field.heading_html.is_some() {
            translated.heading_html = text("heading_html", &field.heading_html)
                .map(|html| crate::resource::rich_text::clean(&html));
        }
        if let Some(table) = translated.array.as_mut() {
            for column in &mut table.columns {
                let key = format!(
                    "resources.{}.array_columns.{}.{}",
                    resource.name, field.key, column.key
                );
                column.label = self.get_or(&key, &column.label);
            }
        }
        translated.help = text("help", &field.help);
        translated.help_html = text("help_html", &field.help_html)
            .map(|html| crate::resource::rich_text::clean(&html));
        translated.tooltip = text("tooltips", &field.tooltip);
        translated.label_help = text("label_help", &field.label_help);
        translated.placeholder = text("placeholders", &field.placeholder);
        translated.select_blank_label = text("blank_choices", &field.select_blank_label);
        if field.has_value_mapping() {
            translated.default = field.default_for_form();
        }
        translated.look.pairs.key_label = text("key_labels", &field.look.pairs.key_label);
        translated.look.pairs.value_label = text("value_labels", &field.look.pairs.value_label);
        translated.look.pairs.add_label = text("add_labels", &field.look.pairs.add_label);
        translated.look.pairs.remove_label = text("remove_labels", &field.look.pairs.remove_label);
        // An item's fields are worded under their list: `links.label`.
        for item in &mut translated.look.list.fields {
            let mut nested = item.clone();
            nested.key = format!("{}.{}", field.key, item.key);
            nested.label = self.item_label(resource, field, item);
            let mut worded = self.field(resource, &nested);
            worded.key = std::mem::take(&mut item.key);
            *item = worded;
        }
        if let Some(bar) = &mut translated.look.bar {
            bar.suffix = text("suffixes", &bar.suffix);
            for step in &mut bar.steps {
                let path = format!(
                    "resources.{}.steps.{}.{}",
                    resource.name, field.key, step.at
                );
                step.label = self.get_or(&path, &step.label);
            }
        }
        for (key, hint) in &mut translated.look.pairs.row_hints {
            let path = format!("resources.{}.row_hints.{}.{key}", resource.name, field.key);
            *hint = self.get_or(&path, hint);
        }
        for choice in &mut translated.options {
            let default = if field.kind == crate::Kind::Country {
                self.get_or(&format!("countries.{}", choice.value), &choice.value)
            } else {
                choice.label.clone()
            };
            choice.label = self.option_label(resource, &field.key, &choice.value, &default);
            if let Some(group) = &choice.group {
                let path = format!(
                    "resources.{}.option_groups.{}.{group}",
                    resource.name, field.key
                );
                choice.group = Some(self.get_or(&path, group));
            }
        }
        if let Some(list) = &mut translated.look.checkbox_list {
            for (key, detail) in &mut list.details {
                let path = format!(
                    "resources.{}.option_descriptions.{}.{key}",
                    resource.name, field.key
                );
                if let Some(value) = self.0.get(&path) {
                    detail.description = Some(value.clone());
                }
            }
        }
        if field.kind == crate::Kind::Country {
            translated
                .options
                .sort_by_cached_key(|choice| choice.label.to_lowercase());
        }
        translated
    }

    fn merge(&mut self, yaml: &str) -> Result<()> {
        let value: Value = serde_yaml_ng::from_str(yaml)
            .map_err(|e| Error::Message(format!("invalid locale file: {e}")))?;
        let mut layer = BTreeMap::new();
        flatten("", &value, &mut layer)?;
        for key in layer.keys() {
            if !key.starts_with("plurals.") {
                for form in PLURAL_FORMS {
                    self.0.remove(&format!("plurals.{key}.{form}"));
                }
            }
        }
        self.0.extend(layer);
        Ok(())
    }

    /// Look up `key`, filling in each `%{name}` placeholder.
    pub fn t(&self, key: &str, values: &[(&str, &str)]) -> String {
        let count = values.iter().find(|(name, _)| *name == "count");
        let template = self.0.get(key).map_or(key, String::as_str);
        let template = count
            .and_then(|(_, count)| count.parse::<u64>().ok())
            .and_then(|count| {
                if !self.0.contains_key(&format!("plurals.{key}.other")) {
                    return None;
                }
                let form = match self.1.as_ref()?.category_for(count) {
                    PluralCategory::Zero => "zero",
                    PluralCategory::One => "one",
                    PluralCategory::Two => "two",
                    PluralCategory::Few => "few",
                    PluralCategory::Many => "many",
                    PluralCategory::Other => "other",
                };
                self.0
                    .get(&format!("plurals.{key}.{form}"))
                    .map(String::as_str)
            })
            .unwrap_or(template);
        values
            .iter()
            .fold(template.to_string(), |text, (name, value)| {
                text.replace(&format!("%{{{name}}}"), value)
            })
    }
}

/// `{locale}.yml` followed by every `*.{locale}.yml`.
fn app_files(locale: &str, dir: &Path) -> Result<Vec<PathBuf>> {
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let main = format!("{locale}.yml");
    let suffix = format!(".{main}");
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name == main || name.ends_with(&suffix) {
            files.push(path);
        }
    }
    // The main file first, so the more specific ones override it.
    files.sort_by_key(|p| (!p.ends_with(&main), p.clone()));
    Ok(files)
}

/// The language to answer in: the one the user chose, else the first of the
/// browser's `Accept-Language` that's offered, else the default (the first).
pub(crate) fn pick<'a>(
    offered: &'a [String],
    chosen: Option<&str>,
    accept_language: Option<&str>,
) -> &'a str {
    let find = |tag: &str| offered.iter().find(|o| o.eq_ignore_ascii_case(tag));
    chosen
        .and_then(find)
        .or_else(|| {
            accept_language?.split(',').find_map(|entry| {
                let tag = entry.split(';').next()?.trim();
                // `vi-VN` is satisfied by `vi`.
                find(tag).or_else(|| find(tag.split('-').next()?))
            })
        })
        .unwrap_or(&offered[0])
}

fn check_record_message(path: &str, value: &Value) -> Result<()> {
    let mut parts = path.splitn(4, '.');
    let key = match parts.next() {
        Some("record_messages") => path.strip_prefix("record_messages."),
        Some("resources") if parts.next().is_some() && parts.next() == Some("messages") => {
            parts.next()
        }
        _ => return Ok(()),
    };
    let problem = match key {
        None => {
            if value
                .as_mapping()
                .is_some_and(|map| map.keys().all(Value::is_string))
            {
                return Ok(());
            }
            "must be a map with record message names as keys"
        }
        Some(
            "created" | "updated" | "deleted" | "trashed" | "create_failed" | "update_failed"
            | "delete_failed",
        ) => {
            if value.as_str().is_some_and(|text| !text.trim().is_empty()) {
                return Ok(());
            }
            "must be nonblank text"
        }
        Some(_) => "is not a supported record message",
    };
    Err(Error::Message(format!("locale key `{path}` {problem}")))
}

fn flatten(prefix: &str, value: &Value, into: &mut BTreeMap<String, String>) -> Result<()> {
    check_record_message(prefix, value)?;
    if let Some(key) = prefix.strip_prefix("plurals.") {
        // A message has a category map. Above that, the usual nested message
        // keys form a namespace such as `values.item_count`.
        let invalid = || {
            Error::Message(format!(
                "locale key `{prefix}` needs plural forms with nonblank text and an `other` form"
            ))
        };
        let map = value.as_mapping().ok_or_else(invalid)?;
        if map.values().any(|value| !value.is_mapping()) || map.is_empty() {
            let mut other = None;
            for (form, value) in map {
                let form = form
                    .as_str()
                    .filter(|form| PLURAL_FORMS.contains(form))
                    .ok_or_else(invalid)?;
                let text = value
                    .as_str()
                    .filter(|text| !text.trim().is_empty())
                    .ok_or_else(invalid)?;
                if form == "other" {
                    other = Some(text);
                }
                into.insert(format!("{prefix}.{form}"), text.to_string());
            }
            into.insert(key.to_string(), other.ok_or_else(invalid)?.to_string());
            return Ok(());
        }
    }
    if prefix == "plurals" && !value.is_mapping() {
        return Err(Error::Message("locale key `plurals` must be a map".into()));
    }
    match value {
        Value::Mapping(map) => {
            for (key, value) in map {
                let Some(key) = key.as_str() else { continue };
                let key = if prefix.is_empty() {
                    key.to_string()
                } else {
                    format!("{prefix}.{key}")
                };
                flatten(&key, value, into)?;
            }
        }
        Value::String(text) => {
            into.insert(prefix.to_string(), text.clone());
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    mod parcels {
        use sea_orm::entity::prelude::*;
        use serde::{Deserialize, Serialize};

        #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
        #[sea_orm(table_name = "parcels")]
        pub struct Model {
            #[sea_orm(primary_key)]
            pub id: i64,
        }

        #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
        pub enum Relation {}

        impl ActiveModelBehavior for ActiveModel {}
    }

    fn nowhere() -> &'static Path {
        Path::new("does-not-exist")
    }

    #[test]
    fn locale_direction_respects_language_region_and_explicit_script() {
        for code in ["ar", "ar-EG", "he", "he-IL", "fa", "en-Arab"] {
            assert_eq!(direction(code), "rtl", "{code}");
        }
        for code in ["en", "vi", "vi-VN", "ar-Latn"] {
            assert_eq!(direction(code), "ltr", "{code}");
        }
    }

    #[test]
    fn chooses_cardinal_forms_and_plain_overrides() {
        let ar = Messages::load("ar-EG", nowhere()).unwrap();
        for (count, expected) in [
            ("0", "لا عناصر"),
            ("1", "عنصر واحد"),
            ("2", "عنصران"),
            ("3", "3 عناصر"),
            ("11", "11 عنصرًا"),
            ("100", "100 عنصر"),
        ] {
            assert_eq!(ar.t("values.item_count", &[("count", count)]), expected);
        }
        let he = Messages::load("he-IL", nowhere()).unwrap();
        assert_eq!(he.t("values.item_count", &[("count", "2")]), "שני פריטים");
        let mut en = Messages::load("en", nowhere()).unwrap();
        assert_eq!(en.t("values.item_count", &[("count", "1")]), "1 item");
        assert_eq!(en.t("values.item_count", &[("count", "2")]), "2 items");
        en.merge("values:\n  item_count: '%{count} units'\n")
            .unwrap();
        assert_eq!(en.t("values.item_count", &[("count", "1")]), "1 units");
        assert!(!en.0.contains_key("plurals.values.item_count.one"));
    }

    #[test]
    fn refuses_invalid_plural_maps() {
        for yaml in [
            "plurals: text",
            "plurals:\n  items:\n    one: An item",
            "plurals:\n  items:\n    other: ''",
            "plurals:\n  items:\n    other: Items\n    several: Items",
        ] {
            let error = Messages::default().merge(yaml).unwrap_err();
            assert!(error.to_string().contains("plurals"), "{error}");
        }
    }

    #[test]
    fn built_in_locales_have_the_same_keys() {
        let (mut en, mut vi) = (Messages::default(), Messages::default());
        en.merge(ENGLISH).unwrap();
        vi.merge(VIETNAMESE).unwrap();
        assert!(en.0.keys().eq(vi.0.keys()));
    }

    #[test]
    fn resource_skill_catalogs_cover_the_same_example() {
        let dir =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("skills/station-resource/assets/locales");
        let en = Messages::load("en", &dir).unwrap();
        let vi = Messages::load("vi", &dir).unwrap();
        assert!(en.0.keys().eq(vi.0.keys()));
        for (key, english, vietnamese) in [
            ("label", "Products", "Sản phẩm"),
            ("fields.name", "Name", "Tên"),
            (
                "actions.count_selected",
                "Count selected",
                "Đếm mục đã chọn",
            ),
            ("filters.exact_name", "Exact name", "Tên chính xác"),
            ("options.status.draft", "Draft", "Bản nháp"),
        ] {
            let key = format!("resources.products.{key}");
            assert_eq!(en.t(&key, &[]), english);
            assert_eq!(vi.t(&key, &[]), vietnamese);
        }
    }

    #[test]
    fn record_messages_take_resource_overrides_and_locale_defaults() {
        let mut messages = Messages::load("vi", nowhere()).unwrap();
        messages
            .merge("resources:\n  parcels:\n    messages:\n      created: Đã nhận kiện hàng\n")
            .unwrap();
        assert_eq!(
            messages.t("resources.parcels.messages.created", &[]),
            "Đã nhận kiện hàng"
        );
        assert_eq!(
            messages.t("record_messages.updated", &[]),
            "Đã lưu thay đổi."
        );
    }

    #[test]
    fn record_messages_reject_bad_declarations() {
        for (yaml, key) in [
            (
                "resources.parcels.messages: true",
                "resources.parcels.messages",
            ),
            (
                "resources.parcels.messages.updated: []",
                "resources.parcels.messages.updated",
            ),
            (
                "resources.parcels.messages.deleetd: Removed",
                "resources.parcels.messages.deleetd",
            ),
            (
                "resources.parcels.messages: {1: Message}",
                "resources.parcels.messages",
            ),
            (
                "record_messages: {deleted: '  '}",
                "record_messages.deleted",
            ),
        ] {
            let error = Messages::default().merge(yaml).unwrap_err();
            assert!(error.to_string().contains(key), "{error}");
        }
    }

    #[test]
    fn picks_choice_then_browser_then_default() {
        let offered = ["vi".to_string(), "en".to_string()];
        assert_eq!(pick(&offered, Some("en"), Some("vi")), "en");
        assert_eq!(pick(&offered, None, Some("fr, en-US;q=0.8")), "en");
        assert_eq!(pick(&offered, Some("fr"), None), "vi");
        assert_eq!(pick(&offered, None, Some("de")), "vi");
    }

    #[test]
    fn a_heading_of_choices_is_translated() {
        let mut vi = Messages::default();
        vi.0.insert(
            "resources.parcels.option_groups.city.North".to_string(),
            "Miền Bắc".to_string(),
        );
        let resource = Resource::new::<parcels::Entity, parcels::ActiveModel>("parcels", "P");
        let groups: &[(&str, &[(&str, &str)])] = &[
            ("North", &[("hn", "Hanoi")]),
            ("South", &[("sg", "Saigon")]),
        ];
        let field = Field::select_grouped("city", groups);
        let options = vi.field(&resource, &field).options;
        assert_eq!(options[0].group.as_deref(), Some("Miền Bắc"));
        assert_eq!(options[1].group.as_deref(), Some("South"));
    }

    #[test]
    fn the_headings_of_key_value_rows_are_translated() {
        let mut vi = Messages::default();
        vi.0.insert(
            "resources.parcels.key_labels.meta".to_string(),
            "Thuộc tính".to_string(),
        );
        let resource = Resource::new::<parcels::Entity, parcels::ActiveModel>("parcels", "P");
        let field = Field::key_value("meta")
            .key_label("Property")
            .value_label("Setting")
            .add_label("Add");
        let shown = vi.field(&resource, &field);
        assert_eq!(shown.look.pairs.key_label.as_deref(), Some("Thuộc tính"));
        assert_eq!(shown.look.pairs.value_label.as_deref(), Some("Setting"));
        assert_eq!(shown.look.pairs.add_label.as_deref(), Some("Add"));
        assert_eq!(shown.look.pairs.remove_label, None);
        vi.0.insert(
            "resources.parcels.row_hints.meta.owner".to_string(),
            "Người phụ trách".to_string(),
        );
        let hinted = Field::key_value("meta")
            .fixed_keys(&["owner", "site"])
            .row_hint("owner", "Who")
            .row_hint("site", "Where");
        let shown = vi.field(&resource, &hinted);
        assert_eq!(shown.look.pairs.row_hints["owner"], "Người phụ trách");
        assert_eq!(shown.look.pairs.row_hints["site"], "Where");
    }

    #[test]
    fn the_marks_and_suffix_of_a_bar_are_translated() {
        let mut vi = Messages::default();
        vi.0.insert(
            "resources.parcels.suffixes.done".to_string(),
            " xong".to_string(),
        );
        vi.0.insert(
            "resources.parcels.steps.done.50".to_string(),
            "Nửa".to_string(),
        );
        let resource = Resource::new::<parcels::Entity, parcels::ActiveModel>("parcels", "P");
        let field = Field::progress("done")
            .suffix("%")
            .steps(&[(50, "Half"), (100, "Done")]);
        let bar = vi.field(&resource, &field).look.bar.unwrap();
        assert_eq!(bar.suffix.as_deref(), Some(" xong"));
        assert_eq!(bar.steps[0].label, "Nửa");
        assert_eq!(bar.steps[1].label, "Done");
    }

    #[test]
    fn an_empty_state_is_the_written_one_unless_translated() {
        let plain = Resource::new::<parcels::Entity, parcels::ActiveModel>("parcels", "P");
        let mut vi = Messages::default();
        assert_eq!(vi.empty_state(&plain), None);
        let written = plain.empty_state("None yet", "Make one");
        assert_eq!(
            vi.empty_state(&written),
            Some(("None yet".to_string(), Some("Make one".to_string())))
        );
        vi.0.insert(
            "resources.parcels.empty_title".to_string(),
            "Chưa có gì".to_string(),
        );
        assert_eq!(
            vi.empty_state(&written),
            Some(("Chưa có gì".to_string(), Some("Make one".to_string())))
        );
        // A translation alone is enough to give a resource an empty state.
        assert_eq!(
            vi.empty_state(&Resource::new::<parcels::Entity, parcels::ActiveModel>(
                "parcels", "P"
            )),
            Some(("Chưa có gì".to_string(), None))
        );
    }

    #[test]
    fn the_fields_of_a_repeaters_items_are_translated() {
        let mut vi = Messages::default();
        vi.0.insert(
            "resources.parcels.fields.links.url".to_string(),
            "Địa chỉ".to_string(),
        );
        vi.0.insert(
            "resources.parcels.help.links.url".to_string(),
            "Đầy đủ".to_string(),
        );
        let resource = Resource::new::<parcels::Entity, parcels::ActiveModel>("parcels", "P");
        let field = Field::repeater("links", [Field::text("label"), Field::text("url")]);
        let shown = vi.field(&resource, &field);
        assert_eq!(shown.look.list.fields[0].label, "Label");
        assert_eq!(shown.look.list.fields[1].label, "Địa chỉ");
        assert_eq!(shown.look.list.fields[1].help.as_deref(), Some("Đầy đủ"));
        assert_eq!(shown.look.list.fields[1].key, "url");
    }

    #[test]
    fn an_items_label_is_the_same_on_the_form_and_in_its_error() {
        let mut vi = Messages::default();
        vi.0.insert(
            "resources.parcels.fields.links.url".to_string(),
            "Địa chỉ".to_string(),
        );
        vi.0.insert("errors.required".to_string(), "%{field} trống".to_string());
        let resource = Resource::new::<parcels::Entity, parcels::ActiveModel>("parcels", "P");
        let field = Field::repeater("links", [Field::text("url").required()]);
        let shown = vi.field(&resource, &field).look.list.fields[0]
            .label
            .clone();
        let sent = serde_json::json!([{ "url": "" }]);
        let errors = resource
            .check_items(&field, Some(&sent), true, &vi)
            .unwrap_err();
        assert_eq!(shown, "Địa chỉ");
        assert_eq!(errors["links.0.url"], format!("{shown} trống"));
    }

    #[test]
    fn fills_placeholders() {
        let vi = Messages::load("vi", nowhere()).unwrap();
        assert_eq!(
            vi.t("errors.required", &[("field", "Tên")]),
            "Tên không được để trống"
        );
    }

    #[test]
    fn unknown_locale_needs_an_app_file() {
        assert!(Messages::load("fr", nowhere()).is_err());
    }

    #[test]
    fn app_file_overrides_and_falls_back_to_english() {
        let dir = std::env::temp_dir().join(format!("station-i18n-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("fr.yml"), "actions:\n  save: Enregistrer\n").unwrap();
        let fr = Messages::load("fr", &dir).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(fr.t("actions.save", &[]), "Enregistrer");
        assert_eq!(fr.t("actions.cancel", &[]), "Cancel");
    }

    #[test]
    fn reads_split_files_for_the_locale_only() {
        let dir = std::env::temp_dir().join(format!("station-split-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let write = |name: &str, yaml: &str| std::fs::write(dir.join(name), yaml).unwrap();
        write("en.yml", "actions:\n  save: Main\n  new: Create\n");
        write(
            "products.en.yml",
            "actions:\n  save: Specific\nresources:\n  products:\n    label: Goods\n",
        );
        write(
            "categories.en.yml",
            "resources:\n  categories:\n    label: Groups\n",
        );
        write("products.vi.yml", "actions:\n  cancel: Khác\n");

        let en = Messages::load("en", &dir).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();

        assert_eq!(en.t("resources.products.label", &[]), "Goods");
        assert_eq!(en.t("resources.categories.label", &[]), "Groups");
        assert_eq!(en.t("actions.new", &[]), "Create");
        assert_eq!(en.t("actions.save", &[]), "Specific");
        assert_eq!(en.t("actions.cancel", &[]), "Cancel");
    }
}
