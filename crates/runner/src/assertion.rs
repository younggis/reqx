//! 声明式断言引擎：StatusCode / JsonPath / DurationMs / BodyContains / Regex / Header。

use apiforge_core::{AssertionRule, CompareOp, ResponseSnapshot};
use jsonpath_rust::JsonPath;
use regex::Regex;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssertionOutcome {
    pub index: usize,
    pub passed: bool,
    pub message: String,
}

fn value_to_string(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn compare(actual: &str, op: CompareOp, expected: Option<&str>) -> (bool, String) {
    if op == CompareOp::Exists {
        let passed = !actual.is_empty();
        return (passed, format!("exists={passed}"));
    }
    let expected = expected.unwrap_or("");
    let passed = match op {
        CompareOp::Eq | CompareOp::NotEq => {
            let equal = actual == expected
                || match (actual.parse::<f64>(), expected.parse::<f64>()) {
                    (Ok(a), Ok(b)) => (a - b).abs() < f64::EPSILON,
                    _ => false,
                };
            if op == CompareOp::Eq { equal } else { !equal }
        }
        CompareOp::Gt | CompareOp::Lt | CompareOp::Gte | CompareOp::Lte => {
            match (actual.parse::<f64>(), expected.parse::<f64>()) {
                (Ok(a), Ok(b)) => match op {
                    CompareOp::Gt => a > b,
                    CompareOp::Lt => a < b,
                    CompareOp::Gte => a >= b,
                    _ => a <= b,
                },
                _ => match op {
                    CompareOp::Gt => actual > expected,
                    CompareOp::Lt => actual < expected,
                    CompareOp::Gte => actual >= expected,
                    _ => actual <= expected,
                },
            }
        }
        CompareOp::Contains => actual.contains(expected),
        CompareOp::Exists => unreachable!(),
    };
    (passed, format!("actual={actual} {} {expected}", op.as_str()))
}

/// 判定单条断言。
pub fn evaluate(rule: &AssertionRule, response: &ResponseSnapshot) -> AssertionOutcome {
    let (passed, message) = match rule {
        AssertionRule::StatusCode { expected } => {
            let passed = response.status == *expected;
            (passed, format!("status={} expected={expected}", response.status))
        }
        AssertionRule::JsonPath { path, op, expected } => {
            match serde_json::from_str::<serde_json::Value>(&response.body) {
                Err(err) => (false, format!("response body is not JSON: {err}")),
                Ok(json) => match json.query(path) {
                    Err(err) => (false, format!("invalid JSONPath '{path}': {err}")),
                    Ok(values) if values.is_empty() => {
                        (false, format!("JSONPath '{path}' matched nothing"))
                    }
                    Ok(values) => {
                        let actual = value_to_string(values[0]);
                        compare(&actual, *op, expected.as_deref())
                    }
                },
            }
        }
        AssertionRule::DurationMs { op, expected } => {
            compare(&response.duration_ms.to_string(), *op, Some(&expected.to_string()))
        }
        AssertionRule::BodyContains { text } => {
            let passed = response.body.contains(text);
            (passed, format!("body contains '{text}'={passed}"))
        }
        AssertionRule::JsonSchema { schema } => {
            let schema_value: serde_json::Value = match serde_json::from_str(schema) {
                Ok(value) => value,
                Err(err) => {
                    return AssertionOutcome { index: 0, passed: false, message: format!("invalid JSON Schema: {err}") }
                }
            };
            let body: serde_json::Value = match serde_json::from_str(&response.body) {
                Ok(value) => value,
                Err(err) => {
                    return AssertionOutcome { index: 0, passed: false, message: format!("response body is not JSON: {err}") }
                }
            };
            match jsonschema::validator_for(&schema_value) {
                Ok(validator) => {
                    let errors: Vec<String> = validator.iter_errors(&body).map(|err| err.to_string()).collect();
                    let passed = errors.is_empty();
                    let message = if passed {
                        "JSON Schema 校验通过".to_owned()
                    } else {
                        format!("JSON Schema 失败: {}", errors.join("; "))
                    };
                    (passed, message)
                }
                Err(err) => (false, format!("invalid JSON Schema: {err}")),
            }
        }
        AssertionRule::Regex { pattern } => match Regex::new(pattern) {
            Err(err) => (false, format!("invalid regex: {err}")),
            Ok(re) => {
                let passed = re.is_match(&response.body);
                (passed, format!("regex '{pattern}' matched={passed}"))
            }
        },
        AssertionRule::Header { name, op, expected } => {
            let actual = response
                .headers
                .iter()
                .find(|h| h.key.eq_ignore_ascii_case(name))
                .map(|h| h.value.as_str())
                .unwrap_or("");
            let (passed, detail) = compare(actual, *op, expected.as_deref());
            (passed, format!("header {name}: {detail}"))
        }
    };
    AssertionOutcome { index: 0, passed, message }
}

pub fn evaluate_all(rules: &[AssertionRule], response: &ResponseSnapshot) -> Vec<AssertionOutcome> {
    rules
        .iter()
        .enumerate()
        .map(|(index, rule)| {
            let mut outcome = evaluate(rule, response);
            outcome.index = index;
            outcome
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use apiforge_core::{RequestIR, ResponseMeta};

    fn response(body: &str, status: u16, duration_ms: u64) -> ResponseSnapshot {
        let meta = ResponseMeta {
            status,
            status_text: "OK".into(),
            headers: vec![apiforge_core::KeyValueItem::new("X-Token", "abc", true)],
            content_type: "application/json".into(),
        };
        ResponseSnapshot::new(meta, &RequestIR::default(), duration_ms, body.to_owned())
    }

    #[test]
    fn evaluates_status_and_jsonpath_operators() {
        let resp = response(r#"{"code":0,"data":{"items":[{"id":7},{"id":9}]},"name":"ok"}"#, 200, 12);
        assert!(evaluate(&AssertionRule::StatusCode { expected: 200 }, &resp).passed);
        assert!(!evaluate(&AssertionRule::StatusCode { expected: 404 }, &resp).passed);
        assert!(evaluate(&AssertionRule::JsonPath {
            path: "$.data.items[*].id".into(),
            op: CompareOp::Contains,
            expected: Some("7".into()),
        }, &resp).passed);
        assert!(evaluate(&AssertionRule::JsonPath {
            path: "$.code".into(),
            op: CompareOp::Eq,
            expected: Some("0".into()),
        }, &resp).passed);
        assert!(evaluate(&AssertionRule::JsonPath {
            path: "$.name".into(),
            op: CompareOp::Exists,
            expected: None,
        }, &resp).passed);
        assert!(!evaluate(&AssertionRule::JsonPath {
            path: "$.missing".into(),
            op: CompareOp::Exists,
            expected: None,
        }, &resp).passed);
    }

    #[test]
    fn evaluates_duration_body_regex_and_header() {
        let resp = response("hello world", 201, 120);
        assert!(evaluate(&AssertionRule::DurationMs { op: CompareOp::Lt, expected: 200 }, &resp).passed);
        assert!(evaluate(&AssertionRule::BodyContains { text: "world".into() }, &resp).passed);
        assert!(evaluate(&AssertionRule::Regex { pattern: "^hello".into() }, &resp).passed);
        assert!(evaluate(&AssertionRule::Header {
            name: "x-token".into(),
            op: CompareOp::Eq,
            expected: Some("abc".into()),
        }, &resp).passed);
        assert!(!evaluate(&AssertionRule::Regex { pattern: "[".into() }, &resp).passed);
    }

    #[test]
    fn evaluates_json_schema() {
        let schema = r#"{"type":"object","required":["code","data"],"properties":{"code":{"type":"integer"},"data":{"type":"string"}},"additionalProperties":false}"#;
        let response = ResponseSnapshot::new(
            ResponseMeta {
                status: 200,
                status_text: "OK".into(),
                headers: vec![],
                content_type: "application/json".into(),
            },
            &RequestIR::default(),
            1,
            r#"{"code":0,"data":"ok"}"#.into(),
        );
        let rule = AssertionRule::JsonSchema { schema: schema.to_owned() };
        assert!(evaluate(&rule, &response).passed);

        let bad = ResponseSnapshot::new(
            ResponseMeta {
                status: 200,
                status_text: "OK".into(),
                headers: vec![],
                content_type: "application/json".into(),
            },
            &RequestIR::default(),
            1,
            r#"{"code":"zero"}"#.into(),
        );
        let outcome = evaluate(&rule, &bad);
        assert!(!outcome.passed);
        assert!(outcome.message.contains("JSON Schema"));

        let invalid = AssertionRule::JsonSchema { schema: "{".to_owned() };
        assert!(!evaluate(&invalid, &response).passed);
    }

    #[test]
    fn evaluate_all_preserves_indices() {
        let resp = response("{}", 200, 1);
        let outcomes = evaluate_all(
            &[
                AssertionRule::StatusCode { expected: 200 },
                AssertionRule::BodyContains { text: "x".into() },
            ],
            &resp,
        );
        assert_eq!(outcomes[0].index, 0);
        assert!(outcomes[0].passed);
        assert_eq!(outcomes[1].index, 1);
        assert!(!outcomes[1].passed);
    }
}
