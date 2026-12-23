//! An example plugin: a note that stays on the device, and a page read from one host.

use copilot_plugin::serde_json::Value;
use copilot_plugin::{HttpRequest, Plugin, fetch, plugin, read, write};

struct Example;

impl Plugin for Example {
    const TOOLS: &'static str = include_str!("../tools.json");

    async fn call(name: String, arguments: Value) -> Result<String, String> {
        match name.as_str() {
            "save_note" => {
                write("note", Some(argument(&arguments, "text")?)).await?;
                Ok("Saved.".to_owned())
            }
            "read_note" => Ok(read("note")
                .await?
                .unwrap_or_else(|| "There is no note.".to_owned())),
            "read_page" => read_page(argument(&arguments, "path")?).await,
            _ => Err("There is no such tool.".to_owned()),
        }
    }
}

plugin!(Example);

async fn read_page(path: &str) -> Result<String, String> {
    let url = format!("https://example.com/{}", path.trim_start_matches('/'));
    let response = fetch(HttpRequest {
        method: "GET",
        url: &url,
        headers: &[("accept", "text/plain")],
        body: None,
    })
    .await?;
    if response.status != 200 {
        return Err(format!("The page answered with {}.", response.status));
    }
    String::from_utf8(response.body).map_err(|_| "The page is not text.".to_owned())
}

fn argument<'a>(arguments: &'a Value, name: &str) -> Result<&'a str, String> {
    arguments[name]
        .as_str()
        .ok_or_else(|| format!("{name} is missing."))
}
