//! `PluginFetcher` on the hardened outbound clients.

use std::time::Duration;

use async_trait::async_trait;
use copilot_core::{
    Blocked, CapError, DomainError, DomainResult, NetworkScope, Outbound, PluginFetcher,
    read_capped,
};
use reqwest::{Client, StatusCode};
use url::Url;

/// The longest a file may take.
const FETCH_SECS: u64 = 15;
const PLUGIN_FETCH: &str = "PLUGIN_FETCH";

pub struct PluginFiles(pub Outbound<Client>);

fn failed(message: impl Into<String>) -> DomainError {
    DomainError::upstream(message, PLUGIN_FETCH)
}

impl PluginFiles {
    async fn read(&self, url: &Url, scope: NetworkScope, limit: usize) -> DomainResult<String> {
        let blocked = || failed("The file's address is not allowed.");
        let client = self.0.pick(url, scope).map_err(|_| blocked())?;
        let response = client.get(url.clone()).send().await.map_err(|error| {
            // Without the URL, which may hold something private.
            let error = error.without_url();
            tracing::warn!(error = %error, "plugins.fetch.failed");
            match Blocked::find(&error) {
                Some(_) => blocked(),
                None => failed("The file's server cannot be reached."),
            }
        })?;
        match response.status() {
            StatusCode::OK => {}
            StatusCode::NOT_FOUND => return Err(failed("The file does not exist.")),
            status if status.is_redirection() => {
                return Err(failed("The file has moved. Use the address it is at now."));
            }
            status => {
                return Err(failed(format!(
                    "The file's server answered with status {}.",
                    status.as_u16()
                )));
            }
        }
        let body = read_capped(response.content_length(), response.bytes_stream(), limit)
            .await
            .map_err(|error| match error {
                CapError::TooLarge { .. } => {
                    failed(format!("The file is larger than {} KB.", limit / 1024))
                }
                CapError::Stream(_) => failed("The file's server stopped answering."),
            })?;
        String::from_utf8(body.to_vec()).map_err(|_| failed("The file is not UTF-8 text."))
    }
}

#[async_trait]
impl PluginFetcher for PluginFiles {
    async fn get(&self, url: &Url, scope: NetworkScope, limit: usize) -> DomainResult<String> {
        tokio::time::timeout(
            Duration::from_secs(FETCH_SECS),
            self.read(url, scope, limit),
        )
        .await
        .unwrap_or_else(|_| Err(failed("The file's server took too long.")))
    }
}

#[cfg(test)]
mod tests {
    use copilot_security::Purpose;
    use wiremock::matchers::path;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    #[tokio::test]
    async fn reads_small_text_files_and_nothing_else() {
        let server = MockServer::start().await;
        for (file, answer) in [
            ("/ok", ResponseTemplate::new(200).set_body_string("Hé")),
            ("/big", ResponseTemplate::new(200).set_body_string("12345")),
            ("/binary", ResponseTemplate::new(200).set_body_bytes([0xff])),
            (
                "/moved",
                ResponseTemplate::new(302).insert_header("location", "/ok"),
            ),
            ("/broken", ResponseTemplate::new(500)),
        ] {
            Mock::given(path(file))
                .respond_with(answer)
                .mount(&server)
                .await;
        }
        let files = PluginFiles(copilot_security::clients(Purpose::Tools).unwrap());
        let get = async |file: &str, scope| {
            let url = Url::parse(&server.uri()).unwrap().join(file).unwrap();
            let read = files.get(&url, scope, 4).await;
            read.map_err(|error| error.to_string())
        };
        let private = NetworkScope::Private;
        assert_eq!(get("/ok", private).await.unwrap(), "Hé");
        for (file, message) in [
            ("/big", "larger than"),
            ("/binary", "not UTF-8"),
            ("/moved", "has moved"),
            ("/broken", "status 500"),
            ("/none", "does not exist"),
        ] {
            let error = get(file, private).await.unwrap_err();
            assert!(error.contains(message), "{file}: {error}");
        }
        let error = get("/ok", NetworkScope::Public).await.unwrap_err();
        assert!(error.contains("not allowed"), "{error}");
        let metadata = Url::parse("https://169.254.169.254/latest").unwrap();
        assert!(files.get(&metadata, private, 4).await.is_err());
    }
}
