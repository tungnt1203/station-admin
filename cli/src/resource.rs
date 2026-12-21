use crate::{
    entity::{self, Column},
    project::Project,
    scaffold::Words,
};

const ENTITIES: &str = "src/models/_entities";

/// Columns that shouldn't appear in an admin form unless asked for.
const SECRET: [&str; 4] = ["password", "token", "secret", "api_key"];

pub fn run(project: &Project, name: &str, force: bool) -> Result<(), String> {
    if !project.has("src/admin/mod.rs") {
        return Err("Run `cargo station install` first.".to_string());
    }
    let table = find_table(project, name)?;
    let file = format!("src/admin/{table}.rs");
    if project.has(&file) && !force {
        return Err(format!("{file} already exists. Use --force to replace it."));
    }
    let columns = entity::columns(&project.read(&format!("{ENTITIES}/{table}.rs"))?)?;
    if !columns
        .iter()
        .any(|c| c.name == "id" && is_key(&c.ty) && !c.nullable)
    {
        return Err(format!("`{table}` needs an integer or UUID `id` column."));
    }

    let generated = generate(&table, &columns, &Links::default(), |column| {
        target_of(project, column)
    });
    let registry = register(&project.read("src/admin/mod.rs")?, &table);

    write(project, &file, &generated.code, force)?;
    match registry {
        Some(registry) => {
            if registry != project.read("src/admin/mod.rs")? {
                project.update("src/admin/mod.rs", &registry)?;
                project.format("src/admin/mod.rs");
            }
        }
        None => println!(
            "\nAdd these to src/admin/mod.rs yourself:\n  mod {table};\n  .resource({table}::resource())"
        ),
    }
    for note in generated.notes {
        println!("  note    {note}");
    }
    println!("\nDone. Restart the server and open /admin.");
    Ok(())
}

fn write(project: &Project, file: &str, code: &str, force: bool) -> Result<(), String> {
    if force && project.has(file) {
        project.update(file, code)?;
    } else {
        project.create(file, code)?;
    }
    project.format(file);
    Ok(())
}

/// What the tables of the app are, as far as the panel is concerned.
struct Table {
    name: String,
    columns: Vec<Column>,
}

/// A join table, and each side as its column and the table it points to.
type Join = (String, (String, String), (String, String));

/// Every table that has a model, except the panel's own and the ones that
/// only join two others.
struct Schema {
    resources: Vec<Table>,
    /// `(join table, one side's column and table, the other's)`.
    joins: Vec<Join>,
    notes: Vec<String>,
}

/// The tables the panel keeps for itself, and the migrations'.
const OWN: [&str; 4] = [
    "seaql_migrations",
    "admin_changes",
    "admin_mfa",
    "admin_roles",
];

fn display_of(columns: &[Column]) -> Option<String> {
    ["name", "title", "email"]
        .into_iter()
        .find(|d| columns.iter().any(|c| c.name == *d))
        .map(str::to_string)
}

/// Read every entity of the app.
fn read_schema(project: &Project, words: &Words) -> Result<Schema, String> {
    let dir = project.root.join(ENTITIES);
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .map_err(|e| format!("{ENTITIES}: {e}"))?
        .filter_map(|entry| {
            let name = entry.ok()?.file_name().into_string().ok()?;
            let table = name.strip_suffix(".rs")?.to_string();
            (table != "mod" && table != "prelude" && !OWN.contains(&table.as_str()))
                .then_some(table)
        })
        .collect();
    names.sort();
    // The sign-in table: the people who may be let in are for the app to say.
    let mut notes = Vec::new();
    if let Some(at) = names.iter().position(|n| n == "users") {
        names.remove(at);
        notes.push(words.t("users_left", &[]));
    }
    let mut all = Vec::new();
    for name in &names {
        match entity::columns(&project.read(&format!("{ENTITIES}/{name}.rs"))?) {
            Ok(columns) => all.push(Table {
                name: name.clone(),
                columns,
            }),
            Err(error) => notes.push(words.t("unreadable", &[("table", name), ("error", &error)])),
        }
    }
    let known: Vec<String> = all.iter().map(|t| t.name.clone()).collect();
    let owner_of = |column: &str| -> Option<String> {
        let stem = column.strip_suffix("_id")?;
        plurals(stem).into_iter().find(|t| known.contains(t))
    };
    let mut resources = Vec::new();
    let mut joins = Vec::new();
    for table in all {
        // Two keys to two other tables, and nothing else but bookkeeping.
        let own: Vec<&Column> = table
            .columns
            .iter()
            .filter(|c| !matches!(c.name.as_str(), "id" | "created_at" | "updated_at"))
            .collect();
        let sides: Vec<(String, String)> = own
            .iter()
            .filter(|c| is_key(&c.ty))
            .filter_map(|c| Some((c.name.clone(), owner_of(&c.name)?)))
            .collect();
        if own.len() == 2
            && sides.len() == 2
            && sides[0].1 != sides[1].1
            && sides[0].1 != table.name
            && sides[1].1 != table.name
        {
            joins.push((table.name.clone(), sides[0].clone(), sides[1].clone()));
        } else {
            resources.push(table);
        }
    }
    Ok(Schema {
        resources,
        joins,
        notes,
    })
}

/// Tables that can be resources, with `id` in the form the panel takes.
fn usable(table: &Table) -> bool {
    table
        .columns
        .iter()
        .any(|c| c.name == "id" && is_key(&c.ty) && !c.nullable)
}

/// The table `column` points to, among `tables`.
fn points_to(tables: &[&Table], table: &Table, column: &Column) -> Option<String> {
    let stem = column.name.strip_suffix("_id")?;
    if !is_key(&column.ty) {
        return None;
    }
    let target = plurals(stem)
        .into_iter()
        .find(|t| tables.iter().any(|o| o.name == *t))?;
    (target != table.name).then_some(target)
}

/// The tables in the order they can be written in: each after those it points to.
fn in_order<'a>(tables: &[&'a Table]) -> (Vec<&'a Table>, Vec<(String, String)>) {
    let mut done: Vec<&Table> = Vec::new();
    let mut left: Vec<&Table> = tables.to_vec();
    // Pointers given up on, to break a cycle.
    let mut cut = Vec::new();
    while !left.is_empty() {
        let ready = left.iter().position(|table| {
            table.columns.iter().all(|c| {
                points_to(tables, table, c).is_none_or(|target| {
                    done.iter().any(|d| d.name == target)
                        || cut.contains(&(table.name.clone(), c.name.clone()))
                })
            })
        });
        match ready {
            Some(at) => done.push(left.remove(at)),
            None => {
                // A cycle: the first that is left gives up its pointers to what is left.
                let table = left[0];
                for c in &table.columns {
                    if points_to(tables, table, c).is_some_and(|t| left.iter().any(|l| l.name == t))
                    {
                        cut.push((table.name.clone(), c.name.clone()));
                    }
                }
            }
        }
    }
    (done, cut)
}

pub fn run_all(project: &Project, force: bool) -> Result<(), String> {
    let words = Words::current();
    if !project.has("src/admin/mod.rs") {
        return Err(words.t("install_first", &[]));
    }
    let schema = read_schema(project, &words)?;
    let (usable_tables, unusable): (Vec<&Table>, Vec<&Table>) =
        schema.resources.iter().partition(|t| usable(t));
    if usable_tables.is_empty() {
        return Err(words.t("all_none", &[("dir", ENTITIES)]));
    }
    let mut notes = schema.notes.clone();
    for table in unusable {
        notes.push(words.t("no_id", &[("table", &table.name)]));
    }
    let (order, cut) = in_order(&usable_tables);
    let by_name = |name: &str| usable_tables.iter().copied().find(|t| t.name == name);

    let (mut made, mut skipped) = (0, 0);
    let mut seen: Vec<&Table> = Vec::new();
    for table in &order {
        // What points here, and what joins this to something.
        let mut links = Links::default();
        for other in &usable_tables {
            for column in &other.columns {
                let reaches = points_to(&usable_tables, other, column).as_deref()
                    == Some(&table.name)
                    && !cut.contains(&(other.name.clone(), column.name.clone()))
                    && display_of(&table.columns).is_some();
                if reaches {
                    links
                        .has_many
                        .push((other.name.clone(), column.name.clone()));
                }
            }
        }
        for (join, a, b) in &schema.joins {
            for ((own, here), (other, there)) in [(a, b), (b, a)] {
                if *here != table.name {
                    continue;
                }
                match by_name(there).and_then(|t| display_of(&t.columns)) {
                    Some(display) => links.many_to_many.push(ManyToMany {
                        join: join.clone(),
                        target: there.clone(),
                        display,
                        own: own.clone(),
                        other: other.clone(),
                    }),
                    None => {
                        notes.push(words.t("join_skipped", &[("table", join), ("target", there)]))
                    }
                }
            }
        }
        let target = |column: &str| {
            let stem = column.strip_suffix("_id")?;
            let found = plurals(stem)
                .into_iter()
                .find(|t| seen.iter().any(|s| s.name == *t))?;
            let display = display_of(&by_name(&found)?.columns)?;
            (!cut.contains(&(table.name.clone(), column.to_string()))).then_some((found, display))
        };
        let generated = generate(&table.name, &table.columns, &links, target);
        notes.extend(
            generated
                .notes
                .iter()
                .map(|n| format!("{}: {n}", table.name)),
        );
        let file = format!("src/admin/{}.rs", table.name);
        if project.has(&file) && !force {
            notes.push(words.t("skipped", &[("file", &file)]));
            skipped += 1;
        } else {
            write(project, &file, &generated.code, force)?;
            made += 1;
        }
        let admin = project.read("src/admin/mod.rs")?;
        if !admin.contains(&format!("mod {};", table.name)) {
            match register(&admin, &table.name) {
                Some(registry) => {
                    project.update("src/admin/mod.rs", &registry)?;
                    project.format("src/admin/mod.rs");
                }
                None => notes.push(words.t("register_by_hand", &[("table", &table.name)])),
            }
        }
        seen.push(table);
    }
    for (join, a, b) in &schema.joins {
        notes.push(words.t("join", &[("table", join), ("a", &a.1), ("b", &b.1)]));
    }
    for (table, column) in &cut {
        notes.push(words.t("cycle", &[("table", table), ("column", column)]));
    }
    for note in notes {
        println!("  note    {note}");
    }
    println!(
        "\n{}",
        words.t(
            "all_done",
            &[
                ("made", &made.to_string()),
                ("skipped", &skipped.to_string())
            ]
        )
    );
    Ok(())
}

/// Accept `product` or `products`, `category` or `categories`.
fn find_table(project: &Project, name: &str) -> Result<String, String> {
    let name = name.to_lowercase();
    plurals(&name)
        .into_iter()
        .find(|t| project.has(&format!("{ENTITIES}/{t}.rs")))
        .ok_or_else(|| {
            format!(
                "No model for `{name}` in {ENTITIES}/.\n\
                 Create it first: cargo loco generate model {name} title:string!"
            )
        })
}

/// The name itself, then its likely plurals.
fn plurals(name: &str) -> Vec<String> {
    let mut all = vec![name.to_string()];
    if let Some(stem) = name.strip_suffix('y') {
        all.push(format!("{stem}ies"));
    }
    all.push(format!("{name}s"));
    all.push(format!("{name}es"));
    all
}

/// For `category_id`: the registered resource it points to, and the column to
/// show for it.
fn target_of(project: &Project, column: &str) -> Option<(String, String)> {
    let stem = column.strip_suffix("_id")?;
    let table = plurals(stem)
        .into_iter()
        .find(|t| project.has(&format!("src/admin/{t}.rs")))?;
    let source = project.read(&format!("{ENTITIES}/{table}.rs")).ok()?;
    let columns = entity::columns(&source).ok()?;
    let display = ["name", "title", "email"]
        .into_iter()
        .find(|d| columns.iter().any(|c| c.name == *d))?;
    Some((table, display.to_string()))
}

struct Generated {
    code: String,
    notes: Vec<String>,
}

/// What a generated resource says about the others, found from the whole
/// schema: `--all` fills it in.
#[derive(Default)]
struct Links {
    /// `(table, column)`: tables with a column pointing here.
    has_many: Vec<(String, String)>,
    many_to_many: Vec<ManyToMany>,
}

/// A table joining this one to `target`.
struct ManyToMany {
    join: String,
    target: String,
    display: String,
    /// The join table's column pointing here, and the one pointing to the target.
    own: String,
    other: String,
}

fn generate(
    table: &str,
    columns: &[Column],
    links: &Links,
    target: impl Fn(&str) -> Option<(String, String)>,
) -> Generated {
    let mut fields = Vec::new();
    let mut notes = Vec::new();
    let mut searchable = false;
    // Timestamps go last.
    let mut timestamps = Vec::new();

    for column in columns {
        let name = column.name.as_str();
        if name == "id" || name == "updated_at" {
            continue;
        }
        if SECRET.iter().any(|s| name.contains(s)) {
            notes.push(format!("left out `{name}`: it looks secret"));
            continue;
        }
        let ty = column.ty.rsplit("::").next().unwrap_or_default();

        let field = if ty.starts_with("DateTime") {
            let field = format!("Field::datetime(\"{name}\").sortable()");
            timestamps.push(field);
            continue;
        } else if ty == "String" && column.long_text {
            format!("Field::textarea(\"{name}\")")
        } else if ty == "Date" || ty == "NaiveDate" {
            format!("Field::date(\"{name}\").sortable()")
        } else if ty == "Time" || ty == "NaiveTime" {
            format!("Field::time(\"{name}\").sortable()")
        } else if ty == "Json" {
            format!("Field::json(\"{name}\")")
        } else if ty == "String" && name == "email" {
            searchable = true;
            format!("Field::email(\"{name}\").searchable().sortable()")
        } else if ty == "String" {
            let extra = if searchable {
                ""
            } else {
                ".searchable().sortable()"
            };
            searchable = true;
            format!("Field::text(\"{name}\"){extra}")
        } else if ty == "bool" {
            format!("Field::boolean(\"{name}\").filterable()")
        } else if let (true, Some((resource, display))) = (is_key(ty), target(name)) {
            format!("Field::belongs_to(\"{name}\", \"{resource}\", \"{display}\").filterable()")
        } else if is_integer(ty) || ty == "f32" || ty == "f64" {
            if name.ends_with("_id") {
                notes.push(format!(
                    "`{name}` is a plain number; for a dropdown, add its table as a resource \
                     and use Field::belongs_to"
                ));
            }
            format!("Field::number(\"{name}\").sortable()")
        } else {
            notes.push(format!(
                "left out `{name}`: {} isn't supported yet",
                column.ty
            ));
            continue;
        };
        fields.push(field);
    }
    fields.extend(timestamps);
    for link in &links.many_to_many {
        let ManyToMany {
            join,
            target,
            display,
            own,
            other,
        } = link;
        fields.push(format!(
            "Field::many_to_many::<{join}::Entity, {join}::ActiveModel>(\"{target}\", \"{target}\", \"{display}\", (\"{own}\", \"{other}\"))"
        ));
    }

    let mut fields: String = fields
        .iter()
        .map(|f| format!("        .field({f})\n"))
        .collect();
    for (child, column) in &links.has_many {
        fields.push_str(&format!("        .has_many(\"{child}\", \"{column}\")\n"));
    }
    let label = humanize(table);
    let joins: String = links
        .many_to_many
        .iter()
        .map(|l| format!("use crate::models::_entities::{};\n", l.join))
        .collect();
    let code = format!(
        "use station::{{Field, Resource}};

{joins}use crate::models::_entities::{table}::{{ActiveModel, Entity}};

pub fn resource() -> Resource {{
    Resource::new::<Entity, ActiveModel>(\"{table}\", \"{label}\")
{fields}}}
"
    );
    Generated { code, notes }
}

/// Whether a column of this type can be an id, or point to one.
fn is_key(ty: &str) -> bool {
    is_integer(ty) || ty.rsplit("::").next() == Some("Uuid")
}

fn is_integer(ty: &str) -> bool {
    matches!(
        ty,
        "i8" | "i16" | "i32" | "i64" | "u8" | "u16" | "u32" | "u64"
    )
}

/// `created_at` -> `Created at`
pub(crate) fn humanize(name: &str) -> String {
    let spaced = name.replace('_', " ");
    let mut chars = spaced.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// Add `mod x;` and `.resource(x::resource())` to the admin module. `None` if
/// it no longer has the shape `install` gave it.
fn register(admin: &str, table: &str) -> Option<String> {
    // rustfmt may have put the whole chain on one line, so don't rely on
    // line breaks. It re-wraps the result afterwards.
    let at = admin.find(".authorize(")?;
    let with_resource = format!(
        "{}.resource({table}::resource())\n        {}",
        &admin[..at],
        &admin[at..]
    );
    // Join the other `mod` lines, or start the block before the first `use`.
    let (at, gap) = match with_resource.find("\nmod ") {
        Some(at) => (at + 1, "\n"),
        None => (with_resource.find("\nuse ")? + 1, "\n\n"),
    };
    Some(format!(
        "{}mod {table};{gap}{}",
        &with_resource[..at],
        &with_resource[at..]
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENTITY: &str = r#"
        pub struct Model {
            pub created_at: DateTimeWithTimeZone,
            pub updated_at: DateTimeWithTimeZone,
            #[sea_orm(primary_key)]
            pub id: i64,
            pub name: String,
            pub price: i64,
            #[sea_orm(column_type = "Text", nullable)]
            pub description: Option<String>,
            pub in_stock: bool,
            pub category_id: Option<i64>,
            pub reset_token: Option<String>,
            pub data: Option<Json>,
            pub born_on: Option<Date>,
            pub opens_at: Option<Time>,
            pub email: String,
            pub photo: Option<Vec<u8>>,
        }
    "#;

    #[test]
    fn guesses_fields_from_column_types() {
        let columns = entity::columns(ENTITY).unwrap();
        let out = generate("products", &columns, &Links::default(), |c| {
            (c == "category_id").then(|| ("categories".into(), "name".into()))
        });
        for expected in [
            r#"Field::text("name").searchable().sortable()"#,
            r#"Field::number("price").sortable()"#,
            r#"Field::textarea("description"))"#,
            r#"Field::boolean("in_stock").filterable()"#,
            r#"Field::belongs_to("category_id", "categories", "name").filterable()"#,
            r#"Field::datetime("created_at").sortable()"#,
            r#"Field::json("data")"#,
            r#"Field::date("born_on").sortable()"#,
            r#"Field::time("opens_at").sortable()"#,
            r#"Field::email("email").searchable().sortable()"#,
        ] {
            assert!(out.code.contains(expected), "{expected}\n{}", out.code);
        }
        for absent in ["updated_at", "reset_token", "\"photo\"", "\"id\""] {
            assert!(!out.code.contains(absent), "{absent}");
        }
        assert_eq!(out.notes.len(), 2);
        syn::parse_file(&out.code).unwrap();
    }

    #[test]
    fn a_uuid_can_point_to_another_table() {
        let entity = r#"
            pub struct Model {
                pub id: Uuid,
                pub title: String,
                pub author_id: Option<Uuid>,
            }
        "#;
        let columns = entity::columns(entity).unwrap();
        let out = generate("posts", &columns, &Links::default(), |c| {
            (c == "author_id").then(|| ("authors".into(), "name".into()))
        });
        let expected = r#"Field::belongs_to("author_id", "authors", "name").filterable()"#;
        assert!(out.code.contains(expected), "{}", out.code);
    }

    #[test]
    fn registers_resources_one_after_another() {
        // Both as `install` writes it, and as rustfmt leaves it.
        for chain in [
            "Station::new(\"A\")\n        .authorize(is_admin)",
            "Station::new(\"A\").authorize(is_admin)",
        ] {
            let admin =
                format!("//! Admin.\n\nuse x;\n\nfn station() -> Station {{\n    {chain}\n}}\n");
            let once = register(&admin, "products").unwrap();
            let twice = register(&once, "categories").unwrap();
            assert!(twice.contains("\nmod categories;\nmod products;\n\nuse x;"));
            let position = |needle| twice.find(needle).unwrap();
            assert!(
                position(".resource(products::resource())")
                    < position(".resource(categories::resource())")
            );
            assert!(position(".resource(categories::resource())") < position(".authorize"));
            syn::parse_file(&twice).unwrap();
        }
    }

    fn entity_source(columns: &[(&str, &str)]) -> String {
        let fields: String = columns
            .iter()
            .map(|(name, ty)| {
                let key = if *name == "id" {
                    "#[sea_orm(primary_key)] "
                } else {
                    ""
                };
                format!("    {key}pub {name}: {ty},\n")
            })
            .collect();
        format!("pub struct Model {{\n{fields}}}\n")
    }

    /// An app with these tables, and an admin that `install` would have made.
    fn app(name: &str, tables: &[(&str, &[(&str, &str)])]) -> Project {
        let root = std::env::temp_dir().join(format!("station-all-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("src/models/_entities")).unwrap();
        std::fs::create_dir_all(root.join("src/admin")).unwrap();
        for (table, columns) in tables {
            std::fs::write(
                root.join(format!("src/models/_entities/{table}.rs")),
                entity_source(columns),
            )
            .unwrap();
        }
        std::fs::write(root.join("src/models/_entities/mod.rs"), "pub mod x;").unwrap();
        std::fs::write(
            root.join("src/admin/mod.rs"),
            "//! Admin.\n\nuse x;\n\npub fn station() -> Station {\n    Station::new(\"A\")\n        .authorize(is_admin)\n}\n",
        )
        .unwrap();
        Project { root }
    }

    const SHOP: &[(&str, &[(&str, &str)])] = &[
        (
            "products",
            &[
                ("id", "i64"),
                ("name", "String"),
                ("category_id", "Option<i64>"),
            ],
        ),
        ("categories", &[("id", "i64"), ("name", "String")]),
        ("tags", &[("id", "i64"), ("title", "String")]),
        ("product_tags", &[("product_id", "i64"), ("tag_id", "i64")]),
        (
            "comments",
            &[("id", "i64"), ("body", "String"), ("product_id", "i64")],
        ),
        ("admin_changes", &[("id", "i64"), ("action", "String")]),
    ];

    #[test]
    fn writes_every_table_after_those_it_points_to_with_its_relations() {
        let project = app("shop", SHOP);
        run_all(&project, false).unwrap();
        let read = |t: &str| project.read(&format!("src/admin/{t}.rs")).unwrap();
        // Each is Rust.
        for table in ["products", "categories", "tags", "comments"] {
            syn::parse_file(&read(table)).unwrap();
        }
        let products = read("products");
        assert!(
            products.contains(r#"Field::belongs_to("category_id", "categories", "name")"#),
            "{products}"
        );
        assert!(
            products.contains(r#".has_many("comments", "product_id")"#),
            "{products}"
        );
        assert!(
            products.contains("many_to_many::<") && products.contains("product_tags::ActiveModel"),
            "{products}"
        );
        assert!(
            products.contains(r#""tags", "tags", "title", ("product_id", "tag_id")"#),
            "{products}"
        );
        assert!(read("categories").contains(r#".has_many("products", "category_id")"#));
        assert!(read("tags").contains(r#"("tag_id", "product_id")"#));
        // The join table and the panel's own are not resources.
        assert!(!project.has("src/admin/product_tags.rs"));
        assert!(!project.has("src/admin/admin_changes.rs"));
        let admin = project.read("src/admin/mod.rs").unwrap();
        for table in ["products", "categories", "tags", "comments"] {
            assert!(admin.contains(&format!("mod {table};")), "{admin}");
            assert!(
                admin.contains(&format!(".resource({table}::resource())")),
                "{admin}"
            );
        }
        syn::parse_file(&admin).unwrap();
        let _ = std::fs::remove_dir_all(&project.root);
    }

    #[test]
    fn leaves_edited_files_alone_unless_forced_and_registers_once() {
        let project = app("force", SHOP);
        run_all(&project, false).unwrap();
        let edited = "// mine\n";
        project.update("src/admin/tags.rs", edited).unwrap();
        run_all(&project, false).unwrap();
        assert_eq!(project.read("src/admin/tags.rs").unwrap(), edited);
        let admin = project.read("src/admin/mod.rs").unwrap();
        assert_eq!(admin.matches("mod tags;").count(), 1, "{admin}");
        assert_eq!(
            admin.matches(".resource(tags::resource())").count(),
            1,
            "{admin}"
        );
        run_all(&project, true).unwrap();
        assert!(project
            .read("src/admin/tags.rs")
            .unwrap()
            .contains("Resource::new"));
        assert!(run(&project, "tag", false).unwrap_err().contains("--force"));
        let _ = std::fs::remove_dir_all(&project.root);
    }

    #[test]
    fn tables_that_point_at_each_other_still_get_written() {
        let project = app(
            "cycle",
            &[
                (
                    "authors",
                    &[
                        ("id", "i64"),
                        ("name", "String"),
                        ("favorite_id", "Option<i64>"),
                    ],
                ),
                (
                    "favorites",
                    &[("id", "i64"), ("name", "String"), ("author_id", "i64")],
                ),
                (
                    "nodes",
                    &[
                        ("id", "i64"),
                        ("name", "String"),
                        ("node_id", "Option<i64>"),
                    ],
                ),
            ],
        );
        run_all(&project, false).unwrap();
        for table in ["authors", "favorites", "nodes"] {
            syn::parse_file(&project.read(&format!("src/admin/{table}.rs")).unwrap()).unwrap();
        }
        // One side of the loop is a dropdown; the other a plain number.
        let both = format!(
            "{}{}",
            project.read("src/admin/authors.rs").unwrap(),
            project.read("src/admin/favorites.rs").unwrap()
        );
        assert_eq!(both.matches("belongs_to").count(), 1, "{both}");
        // A table that points at itself can't use a dropdown for it.
        assert!(!project
            .read("src/admin/nodes.rs")
            .unwrap()
            .contains("belongs_to"));
        let _ = std::fs::remove_dir_all(&project.root);
    }
}
