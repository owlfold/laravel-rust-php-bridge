//! Values written by PHP Laravel's own cache stores (tests/fixtures/make.php), read back.

use owlfold_laravel_php_cache::{Store, decode};
use serde_json::{Value, json};

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/laravel.json")).unwrap()
}

/// What this crate gives for a case: `Cache::get()`'s value, objects and enums as data.
fn expected(case: &Value) -> Value {
    match case["name"].as_str().unwrap() {
        "object" => json!({"__class": "Point", "x": 1, "label": "p", "tags": ["a"]}),
        "enum" => json!({"__enum": "Status:Open"}),
        _ => case["get"].clone(),
    }
}

#[test]
fn every_store_reads_back_what_php_wrote() {
    let data = fixture();
    let cases = data["cases"].as_array().unwrap();
    assert!(cases.len() >= 10);
    for case in cases {
        let name = case["name"].as_str().unwrap();
        for (column, store) in [
            ("postgres", Store::database()),
            ("mysql", Store::database()),
            ("redis", Store::redis()),
        ] {
            // Redis keeps numbers as they are: the stored text is their string form.
            let stored = match &case[column] {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            let want = match (&case[column], column) {
                (Value::Number(n), "redis") => Value::String(n.to_string()),
                _ => expected(case),
            };
            assert_eq!(decode(&stored, &store), Some(want), "{name} from {column}");
        }
    }
}

#[test]
fn postgres_stores_objects_with_private_properties_as_base64() {
    let data = fixture();
    let object = data["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "object")
        .unwrap();
    assert!(!object["postgres"].as_str().unwrap().contains(':'));
    assert!(object["mysql"].as_str().unwrap().contains('\0'));
}
