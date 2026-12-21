//! A `select` whose choices the app works out.

use std::sync::{Arc, Mutex};

use axum::{http::StatusCode, Router};
use loco_rs::app::AppContext;
use sea_orm::{ConnectionTrait, DbBackend, Schema};
use serde_json::{json, Value};
use station::{Field, Resource, Station};

use crate::support::{context, names, page, App};

const PARCELS: &str = "/admin/api/resources/parcels";

mod parcels {
    use sea_orm::entity::prelude::*;
    use serde::{Deserialize, Serialize};

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
    #[sea_orm(table_name = "parcels")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub name: String,
        pub depot: Option<String>,
        pub extras: Option<Json>,
        pub total: Option<i64>,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// The depots open right now, which a test may change.
type Open = Arc<Mutex<Vec<&'static str>>>;

/// Everyone gets the open depots, and `admin` the head office too.
fn depots(open: &Open) -> Field {
    let open = open.clone();
    Field::select_from("depot", move |choosing| {
        let mut depots = open.lock().unwrap().clone();
        if choosing.user_pid == "admin" {
            depots.push("head");
        }
        async move {
            depots
                .into_iter()
                .map(|d| (d.to_string(), format!("Depot {d}")))
                .collect()
        }
    })
}

fn parcels_resource(fields: Vec<Field>) -> Resource {
    let resource = Resource::new::<parcels::Entity, parcels::ActiveModel>("parcels", "Parcels");
    fields.into_iter().fold(resource, Resource::field)
}

fn station(fields: Vec<Field>) -> Station {
    Station::new("Test")
        .resource(parcels_resource(fields).exportable())
        .authorize(|_, _| async { true })
}

async fn database() -> AppContext {
    let ctx = context().await;
    let table = Schema::new(DbBackend::Sqlite).create_table_from_entity(parcels::Entity);
    ctx.db.execute(&table).await.unwrap();
    ctx
}

async fn app() -> (App, Open) {
    let open: Open = Arc::new(Mutex::new(vec!["north", "south"]));
    let extras = Field::select_from("extras", |_| async {
        vec![("gift".to_string(), "Gift wrap".to_string())]
    })
    .multiple();
    let fields = vec![Field::text("name"), depots(&open).filterable(), extras];
    let ctx = database().await;
    let router = station(fields).mount(Router::new(), &ctx).unwrap();
    (App { router }, open)
}

async fn parcel(app: &App, name: &str, depot: &str) -> Value {
    let body = json!({ "name": name, "depot": depot });
    let (status, row) = app.post(PARCELS, body).await;
    assert_eq!(status, StatusCode::CREATED, "{row}");
    row
}

#[tokio::test]
async fn only_what_the_app_offers_this_user_is_saved() {
    let (app, _) = app().await;
    parcel(&app, "A", "head").await;
    let (status, body) = app
        .post(PARCELS, json!({ "name": "B", "depot": "moon" }))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert!(body["errors"]["depot"].is_string(), "{body}");
    let (status, body) = app
        .post(PARCELS, json!({ "name": "B", "extras": ["moon"] }))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");

    let meta = app.get("/admin/api/meta").await.1;
    let depot = &meta["resources"][0]["fields"][1];
    assert_eq!(depot["dynamic"], true);
    assert_eq!(
        depot["options"][2],
        json!({ "value": "head", "label": "Depot head" })
    );
}

#[tokio::test]
async fn labels_reach_the_filter_and_the_csv() {
    let (app, _) = app().await;
    parcel(&app, "A", "north").await;
    parcel(&app, "B", "south").await;
    let (status, list) = app.get(&format!("{PARCELS}?f.depot=south")).await;
    assert_eq!(status, StatusCode::OK, "{list}");
    assert_eq!(names(&list), ["B"]);
    let (_, csv) = page(&app, &format!("{PARCELS}/export")).await;
    assert!(csv.contains("Depot north"), "{csv}");
}

#[tokio::test]
async fn a_record_keeps_a_value_no_longer_offered() {
    let (app, open) = app().await;
    let row = parcel(&app, "A", "north").await;
    let url = format!("{PARCELS}/{}", row["id"]);
    *open.lock().unwrap() = vec!["south"];

    let (status, saved) = app.put(&url, row.clone()).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(saved["depot"], "north");

    // A form for this record offers it; one for a new record doesn't.
    let options = format!("{PARCELS}/options/depot");
    let (_, kept) = app.get(&format!("{options}?record={}", row["id"])).await;
    assert_eq!(
        kept,
        json!([
            { "id": "south", "label": "Depot south" },
            { "id": "head", "label": "Depot head" },
            { "id": "north", "label": "north" },
        ])
    );
    let (_, fresh) = app.get(&options).await;
    assert_eq!(fresh.as_array().unwrap().len(), 2, "{fresh}");

    let (status, _) = app
        .post(PARCELS, json!({ "name": "B", "depot": "north" }))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn what_needs_choices_at_boot_is_refused() {
    let ctx = database().await;
    let open: Open = Arc::default();
    for (field, wrong) in [
        (depots(&open).color("north", station::Tone::Info), "`color`"),
        (depots(&open).filterable_many(), "`filterable_many`"),
        (depots(&open).filter_default("north"), "filter_default"),
    ] {
        let error = station(vec![field])
            .mount(Router::new(), &ctx)
            .expect_err("mounted");
        assert!(error.to_string().contains(wrong), "{error}");
    }
    let money = Field::money("total").currency_in("depot");
    let error = station(vec![money, depots(&open)])
        .mount(Router::new(), &ctx)
        .expect_err("mounted");
    assert!(error.to_string().contains("currency_in"), "{error}");
}
