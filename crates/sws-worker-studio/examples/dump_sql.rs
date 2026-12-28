//! Prints every repository statement as JSON (`[{name, sql, tenant}]`) so the
//! Node SQL-level tests run the exact SQL the Worker binds, against the real
//! migrations, with no extra dependency. Default: the registry statements
//! (`tests/unit/studio-registry.test.mjs`); `--assets`: the asset-store statements
//! (`tests/unit/studio-assets.test.mjs`); `--publish`: the publish-job statements
//! (`tests/unit/studio-publish-sql.test.mjs`); `--deploy`: the publish-target, lease,
//! retained-version, bundle and audit statements (`tests/unit/studio-deploy-sql.test.mjs`);
//! `--auth`: the authentication statements (`tests/unit/studio-auth.test.mjs`,
//! `tenant` is always false there: those statements are scoped by credential id and user instead);
//! `--previews`: the preview statements (`tests/unit/studio-previews.test.mjs`).

use serde_json::json;

fn main() {
    let flag = |f: &str| std::env::args().any(|a| a == f);
    if flag("--analytics") {
        let rows: Vec<_> = sws_worker_studio::analytics::sql::ALL
            .iter()
            .map(|(name, sql, tenant)| json!({ "name": name, "sql": sql, "tenant": tenant }))
            .collect();
        println!("{}", serde_json::Value::Array(rows));
        return;
    }
    if flag("--conversions") {
        let rows: Vec<_> = sws_worker_studio::conversions::sql::ALL
            .iter()
            .map(|(name, sql, tenant)| json!({ "name": name, "sql": sql, "tenant": tenant }))
            .collect();
        println!("{}", serde_json::Value::Array(rows));
        return;
    }
    if flag("--comments") {
        let rows: Vec<_> = sws_worker_studio::comments::sql::ALL
            .iter()
            .map(|(name, sql)| json!({ "name": name, "sql": sql, "tenant": true }))
            .collect();
        println!("{}", serde_json::Value::Array(rows));
        return;
    }
    if flag("--restore") {
        let rows: Vec<_> = sws_worker_studio::restore::sql::ALL
            .iter()
            .map(|(name, sql)| json!({ "name": name, "sql": sql, "tenant": true }))
            .collect();
        println!("{}", serde_json::Value::Array(rows));
        return;
    }
    if flag("--schedule") {
        let rows: Vec<_> = sws_worker_studio::schedule::sql::ALL
            .iter()
            .map(|(name, sql)| json!({ "name": name, "sql": sql, "tenant": true }))
            .collect();
        println!("{}", serde_json::Value::Array(rows));
        return;
    }
    if flag("--auth") {
        let rows: Vec<_> = sws_worker_studio::auth_repo::ALL
            .iter()
            .map(|(name, sql)| json!({ "name": name, "sql": sql, "tenant": false }))
            .collect();
        println!("{}", serde_json::Value::Array(rows));
        return;
    }
    let all = if flag("--previews") {
        sws_worker_studio::preview::sql::ALL
    } else if flag("--inbox") {
        sws_worker_studio::inbox::sql::ALL
    } else if flag("--contacts") {
        sws_worker_studio::contacts::sql::ALL
    } else if flag("--webhooks") {
        sws_worker_studio::webhooks::sql::ALL
    } else if flag("--campaigns") {
        sws_worker_studio::campaigns::sql::ALL
    } else if flag("--inventory") {
        sws_worker_studio::inventory::sql::ALL
    } else if flag("--promotions") {
        sws_worker_studio::promotions::sql::ALL
    } else if flag("--orders") {
        sws_worker_studio::orders::sql::ALL
    } else if flag("--reviews") {
        sws_worker_studio::reviews::sql::ALL
    } else if flag("--assets") {
        sws_worker_studio::asset_repo::ALL
    } else if flag("--publish") {
        sws_worker_studio::publish::sql::ALL
    } else if flag("--deploy") {
        sws_worker_studio::deploy::sql::ALL
    } else {
        sws_worker_studio::repo::ALL
    };
    let rows: Vec<_> = all
        .iter()
        .map(|(name, sql, tenant)| json!({ "name": name, "sql": sql, "tenant": tenant }))
        .collect();
    println!("{}", serde_json::Value::Array(rows));
}
