//! Prints site-Worker repository SQL statements as JSON (`[{name, sql, tenant}]`)
//! so Node `node:sqlite` tests run the exact Worker SQL against real migrations.

use serde_json::json;

fn main() {
    let flag = |f: &str| std::env::args().any(|a| a == f);
    let all = if flag("--visitor-auth") {
        sws_worker_site::visitor_auth::sql::ALL
    } else if flag("--inventory") {
        sws_worker_site::inventory::sql::ALL
    } else if flag("--commerce") {
        sws_worker_site::commerce::sql::ALL
    } else {
        eprintln!("usage: dump_site_sql --visitor-auth | --inventory | --commerce");
        std::process::exit(2);
    };
    let rows: Vec<_> = all
        .iter()
        .map(|(name, sql, tenant)| json!({ "name": name, "sql": sql, "tenant": tenant }))
        .collect();
    println!("{}", serde_json::Value::Array(rows));
}
