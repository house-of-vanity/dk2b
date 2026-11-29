use crate::i18n::Language;
use reqwest::{Url, blocking::Client};
use serde::Deserialize;
use std::{io::Read, sync::mpsc, time::Duration};

const MAX_BODY: u64 = 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Failure {
    Address,
    Connection,
    Timeout,
    Status(u16),
    InvalidList,
    TooLarge,
}

impl Failure {
    pub(super) fn label(&self, lang: Language) -> String {
        match self {
            Self::Address => lang.pick(
                "Enter a valid HTTP or HTTPS API address.",
                "Введите адрес API с http или https.",
            ),
            Self::Connection => lang.pick(
                "Could not connect to the model server.",
                "Не удалось подключиться к серверу моделей.",
            ),
            Self::Timeout => lang.pick(
                "The model server timed out.",
                "Сервер моделей не ответил вовремя.",
            ),
            Self::InvalidList => lang.pick(
                "The server returned an invalid model list.",
                "Сервер вернул некорректный список моделей.",
            ),
            Self::TooLarge => lang.pick(
                "The model list exceeds 1 MB.",
                "Список моделей превышает 1 МБ.",
            ),
            Self::Status(code) => {
                return match *code {
                    401 | 403 => lang.pick(
                        format!("Access denied (HTTP {code}). Check the API key."),
                        format!("Доступ запрещён (HTTP {code}). Проверьте ключ API."),
                    ),
                    _ => lang.pick(
                        format!("The server returned HTTP {code}."),
                        format!("Сервер вернул HTTP {code}."),
                    ),
                };
            }
        }
        .to_owned()
    }
}

fn models_url(base: &str) -> Result<Url, Failure> {
    let mut url = Url::parse(base.trim()).map_err(|_| Failure::Address)?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.query().is_some()
    {
        return Err(Failure::Address);
    }
    let path = url.path().trim_end_matches('/');
    let model_path = format!(
        "{}/models",
        path.strip_suffix("/chat/completions").unwrap_or(path)
    );
    url.set_path(&model_path);
    Ok(url)
}

#[derive(Deserialize)]
struct Model {
    id: String,
}
#[derive(Deserialize)]
struct ModelList {
    data: Vec<Model>,
}

fn fetch(base: &str, key: &str) -> Result<Vec<String>, Failure> {
    let url = models_url(base)?;
    let mut client = Client::builder()
        .timeout(Duration::from_secs(9))
        .connect_timeout(Duration::from_secs(4))
        .redirect(reqwest::redirect::Policy::none());
    if matches!(
        url.host_str(),
        Some("localhost" | "127.0.0.1" | "[::1]" | "::1")
    ) {
        client = client.no_proxy();
    }
    let mut request = client.build().map_err(|_| Failure::Connection)?.get(url);
    if !key.trim().is_empty() {
        request = request.bearer_auth(key.trim());
    }
    let response = request.send().map_err(|e| {
        if e.is_timeout() {
            Failure::Timeout
        } else {
            Failure::Connection
        }
    })?;
    if !response.status().is_success() {
        return Err(Failure::Status(response.status().as_u16()));
    }
    let mut body = Vec::new();
    response
        .take(MAX_BODY + 1)
        .read_to_end(&mut body)
        .map_err(|_| Failure::Connection)?;
    if body.len() as u64 > MAX_BODY {
        return Err(Failure::TooLarge);
    }
    let models: ModelList = serde_json::from_slice(&body).map_err(|_| Failure::InvalidList)?;
    let mut ids: Vec<_> = models
        .data
        .into_iter()
        .map(|m| m.id)
        .filter(|s| !s.trim().is_empty() && s.len() <= 512 && !s.chars().any(char::is_control))
        .collect();
    ids.sort_unstable();
    ids.dedup();
    Ok(ids)
}

type Reply = Result<Vec<String>, Failure>;

#[derive(Default)]
pub(super) struct Discovery {
    fingerprint: Option<blake3::Hash>,
    pending: Option<(blake3::Hash, mpsc::Receiver<Reply>)>,
    pub(super) result: Option<Reply>,
    pub(super) manual: bool,
}

impl Discovery {
    pub(super) fn sync(&mut self, base: &str, key: &str) {
        let mut hash = blake3::Hasher::new();
        hash.update(base.as_bytes())
            .update(&[0])
            .update(key.as_bytes());
        let fingerprint = hash.finalize();
        if self.fingerprint != Some(fingerprint) {
            self.result = None;
            self.manual = false;
            self.fingerprint = Some(fingerprint);
        }
        if let Some((source, rx)) = &self.pending {
            let reply = match rx.try_recv() {
                Ok(reply) => reply,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => Err(Failure::Connection),
            };
            if *source == fingerprint {
                self.result = Some(reply);
            }
            self.pending = None;
        }
    }
    pub(super) fn busy(&self) -> bool {
        self.pending.is_some()
    }
    pub(super) fn start(&mut self, base: String, key: String, ctx: eframe::egui::Context) {
        self.sync(&base, &key);
        if self.busy() {
            return;
        }
        let (tx, rx) = mpsc::sync_channel(1);
        self.pending = Some((self.fingerprint.unwrap(), rx));
        self.result = None;
        self.manual = false;
        let _ = std::thread::Builder::new()
            .name("dk2b-model-discovery".into())
            .spawn(move || {
                let _ = tx.send(fetch(&base, &key));
                ctx.request_repaint_of(eframe::egui::ViewportId::ROOT);
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
    };

    fn server(status: &str, response: &str) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let reply = format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
            response.len()
        );
        (
            format!("http://{address}/local/v1"),
            std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                let headers = BufReader::new(&stream)
                    .lines()
                    .map(Result::unwrap)
                    .take_while(|s| !s.is_empty())
                    .collect::<Vec<_>>();
                stream.write_all(reply.as_bytes()).unwrap();
                headers
            }),
        )
    }
    #[test]
    fn fetch_uses_authenticated_models_route_and_normalizes_ids() {
        let (base, worker) = server(
            "200 OK",
            r#"{"data":[{"id":"q"},{"id":"a"},{"id":"q"},{"id":""}]}"#,
        );
        assert_eq!(
            fetch(&format!("{base}/chat/completions/"), "test-token").unwrap(),
            ["a", "q"]
        );
        let headers = worker.join().unwrap();
        assert_eq!(headers[0], "GET /local/v1/models HTTP/1.1");
        assert!(
            headers
                .iter()
                .any(|s| s.eq_ignore_ascii_case("authorization: Bearer test-token"))
        );
    }
    #[test]
    fn failure_or_empty_list_still_allows_manual_model() {
        for (status, body, expected) in [
            ("401 Unauthorized", "private", Err(Failure::Status(401))),
            ("200 OK", "{}", Err(Failure::InvalidList)),
            ("200 OK", r#"{"data":[]}"#, Ok(vec![])),
        ] {
            let (base, worker) = server(status, body);
            assert_eq!(fetch(&base, ""), expected);
            worker.join().unwrap();
        }
        assert_eq!(models_url("file:///secret"), Err(Failure::Address));
        assert_eq!(models_url("https://"), Err(Failure::Address));
        assert_eq!(
            models_url("http://[::1]:8080/v1/").unwrap().path(),
            "/v1/models"
        );
    }
    #[test]
    fn changed_key_drops_late_result() {
        let mut discovery = Discovery::default();
        discovery.sync("https://a.test/v1", "old");
        let (tx, rx) = mpsc::channel();
        discovery.pending = Some((discovery.fingerprint.unwrap(), rx));
        tx.send(Ok(vec!["private-model".into()])).unwrap();
        discovery.sync("https://a.test/v1", "new");
        assert!(discovery.result.is_none() && !discovery.busy());
    }
}
