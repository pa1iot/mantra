//! The Responses API, which ChatGPT plans and DeepSeek both speak. Always streamed, never stored.
use std::io::{BufRead, BufReader};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::{Value, json};

const OPENAI: &str = "https://api.openai.com/v1";
const DEEPSEEK: &str = "https://api.deepseek.com";
/// The only DeepSeek model that can see screenshots.
pub const DEEPSEEK_MODEL: &str = "deepseek-flash";

/// Which service pays for a request. Chosen by the person, never switched for them.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Default, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    #[default]
    ChatGpt,
    DeepSeek,
}

fn http() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .https_only(true)
        .tls_config(crate::windows_trust())
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(90)))
        .timeout_recv_body(Some(Duration::from_secs(180)))
        .build()
        .into()
}

/// (slug, display name) in the server's order.
pub fn list(token: &str) -> Result<Vec<(String, String)>, String> {
    let mut r = http()
        .get(format!("{OPENAI}/models"))
        .header("Authorization", format!("Bearer {token}"))
        .call()
        .map_err(|e| format!("OpenAI: {e}"))?;
    let status = r.status().as_u16();
    let v: Value = r.body_mut().read_json().unwrap_or_default();
    if status != 200 {
        return Err(explain(status, &v));
    }
    Ok(visible(&v))
}

fn visible(v: &Value) -> Vec<(String, String)> {
    v["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["visibility"] == "list")
        .filter_map(|m| {
            let slug = m["slug"].as_str()?;
            Some((slug.into(), m["display_name"].as_str().unwrap_or(slug).into()))
        })
        .collect()
}

/// One model turn. Returns its output items, to be sent back as history.
pub fn respond(
    provider: Provider,
    token: &str,
    model: &str,
    instructions: &str,
    input: &[Value],
    tools: &Value,
    stop: &AtomicBool,
) -> Result<Vec<Value>, String> {
    let body = body(provider, model, instructions, input, tools);
    let base = if provider == Provider::DeepSeek { DEEPSEEK } else { OPENAI };
    let mut r = http()
        .post(format!("{base}/responses"))
        .header("Authorization", format!("Bearer {token}"))
        .send_json(&body)
        .map_err(|e| format!("The AI service: {e}"))?;
    let status = r.status().as_u16();
    if status != 200 {
        return Err(explain(status, &r.body_mut().read_json().unwrap_or_default()));
    }
    read_stream(BufReader::new(r.into_body().into_reader()), stop)
}

fn body(provider: Provider, model: &str, instructions: &str, input: &[Value], tools: &Value) -> Value {
    let mut body = json!({
        "model": model, "instructions": instructions, "input": input, "tools": tools,
        "store": false, "stream": true,
    });
    if provider == Provider::DeepSeek {
        body["tools"] = tools[0]["tools"].clone(); // no namespaces there
        body["reasoning"] = json!({"effort": "low"});
    } else {
        body["parallel_tool_calls"] = json!(false);
        body["include"] = json!(["reasoning.encrypted_content"]);
    }
    body
}

fn read_stream(reader: impl BufRead, stop: &AtomicBool) -> Result<Vec<Value>, String> {
    let mut items = Vec::new();
    for line in reader.lines() {
        if stop.load(Ordering::SeqCst) {
            return Err("stopped".into());
        }
        let line = line.map_err(|e| format!("The connection to the AI broke: {e}"))?;
        let Some(data) = line.strip_prefix("data:") else { continue };
        let Ok(mut event) = serde_json::from_str::<Value>(data.trim()) else { continue };
        match event["type"].as_str().unwrap_or_default() {
            "response.output_item.done" => items.push(event["item"].take()),
            "response.completed" => return Ok(items),
            "response.failed" => return Err(explain(200, &event["response"])),
            "response.incomplete" => return Err("The model stopped before it finished.".into()),
            "error" => return Err(explain(200, &json!({"error": event}))),
            _ => {}
        }
    }
    Err("The connection to the AI ended early.".into())
}

fn explain(status: u16, v: &Value) -> String {
    let code = v["error"]["code"].as_str().unwrap_or_default();
    match code {
        "subscription_sharing_usage_limit_exceeded" => {
            "Your ChatGPT plan limit is used up. See chatgpt.com/settings/usage.".into()
        }
        "subscription_sharing_user_not_eligible" => "This ChatGPT plan cannot be used in other apps.".into(),
        "subscription_sharing_usage_unavailable" | "subscription_sharing_user_unavailable" => {
            "OpenAI is busy. Try again in a minute.".into()
        }
        _ if status == 401 => "The sign-in or API key was not accepted.".into(),
        _ if status == 402 => "The DeepSeek balance is empty. Top up at platform.deepseek.com.".into(),
        _ => {
            let text = v["error"]["message"].as_str().or(v["detail"].as_str()).unwrap_or("no details");
            format!("AI error {status} {code}: {}", text.chars().take(200).collect::<String>())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_completed_stream_counts() {
        let go = AtomicBool::new(false);
        let item = "event: x\ndata: {\"type\":\"response.output_item.done\",\"item\":{\"type\":\"message\"}}\n\n";
        let done = format!("{item}data: {{\"type\":\"response.completed\"}}\n\n");
        assert_eq!(read_stream(done.as_bytes(), &go).unwrap().len(), 1);
        assert!(read_stream(item.as_bytes(), &go).is_err());
        let failed = "data: {\"type\":\"response.failed\",\"response\":{\"error\":{\"code\":\"subscription_sharing_usage_limit_exceeded\"}}}\n";
        assert!(read_stream(failed.as_bytes(), &go).unwrap_err().contains("limit"));
        assert_eq!(read_stream(done.as_bytes(), &AtomicBool::new(true)).unwrap_err(), "stopped");
    }

    #[test]
    fn each_service_gets_its_own_tool_shape() {
        let tools = crate::safety::tools();
        let openai = body(Provider::ChatGpt, "m", "i", &[], &tools);
        assert_eq!(openai["tools"][0]["type"], "namespace");
        assert_eq!(openai["store"], false);
        let deepseek = body(Provider::DeepSeek, "m", "i", &[], &tools);
        assert!(deepseek["tools"].as_array().unwrap().iter().all(|t| t["type"] == "function"));
        assert!(deepseek.get("include").is_none());
    }

    #[test]
    fn hidden_models_are_left_out() {
        let v = json!({"models":[{"slug":"a","display_name":"A","visibility":"list"},{"slug":"b","visibility":"hide"}]});
        assert_eq!(visible(&v), vec![("a".to_string(), "A".to_string())]);
    }
}
