//! An example plugin: a note that stays on the device, a page of one host, and a page of the user's
//! own server, for which the user enters an address and a token.

use copilot_plugin::serde_json::Value;
use copilot_plugin::{HttpRequest, Plugin, address, fetch, plugin, read, read_secret, write};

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
            "read_page" => {
                let path = argument(&arguments, "path")?;
                read_page("https://example.com", path, None).await
            }
            "read_own_page" => {
                let path = argument(&arguments, "path")?;
                let address = address().await?.ok_or("Enter the address first.")?;
                let token = read_secret("token")
                    .await?
                    .ok_or("Enter the token first.")?;
                read_page(&address, path, Some(&token)).await
            }
            _ => Err("There is no such tool.".to_owned()),
        }
    }
}

plugin!(Example);

async fn read_page(site: &str, path: &str, token: Option<&str>) -> Result<String, String> {
    let url = format!("{site}/{}", path.trim_start_matches('/'));
    let authorization = token.map(|token| format!("Bearer {token}"));
    let mut headers = vec![("accept", "text/plain")];
    if let Some(authorization) = &authorization {
        headers.push(("authorization", authorization));
    }
    let response = fetch(HttpRequest {
        method: "GET",
        url: &url,
        headers: &headers,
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
