//! GPUI's HTTP client, which loads the pictures views draw by URL (avatars, banners, icons, attachments): ureq on a
//! thread per request. GPUI's own default answers nothing.
use std::io::Read;
use std::sync::Arc;

use futures::future::BoxFuture;
use gpui_http_client::http::HeaderValue;
use gpui_http_client::{AsyncBody, HttpClient, Request, Response};

/// Pictures larger than this aren't drawn: the API caps uploads at 32 MiB.
const MAX_BYTES: u64 = 32 * 1024 * 1024;

pub struct UreqClient {
    agent: ureq::Agent,
}

impl UreqClient {
    pub fn new() -> Arc<Self> {
        Arc::new(UreqClient {
            agent: ureq::AgentBuilder::new().timeout_read(std::time::Duration::from_secs(20)).redirects(5).build(),
        })
    }
}

impl HttpClient for UreqClient {
    fn type_name(&self) -> &'static str {
        "duvet-ureq"
    }

    fn user_agent(&self) -> Option<&HeaderValue> {
        None
    }

    fn proxy(&self) -> Option<&gpui_http_client::Url> {
        None
    }

    fn send(&self, req: Request<AsyncBody>) -> BoxFuture<'static, anyhow::Result<Response<AsyncBody>>> {
        let agent = self.agent.clone();
        let (tx, rx) = smol::channel::bounded(1);
        let method = req.method().to_string();
        let uri = req.uri().to_string();
        let headers: Vec<(String, String)> = req
            .headers()
            .iter()
            .filter_map(|(k, v)| v.to_str().ok().map(|v| (k.to_string(), v.to_string())))
            .collect();
        std::thread::spawn(move || {
            let mut r = agent.request(&method, &uri);
            for (k, v) in &headers {
                r = r.set(k, v);
            }
            let result = match r.call() {
                Ok(res) | Err(ureq::Error::Status(_, res)) => {
                    let status = res.status();
                    let mut bytes = Vec::new();
                    match res.into_reader().take(MAX_BYTES).read_to_end(&mut bytes) {
                        Ok(_) => Response::builder()
                            .status(status)
                            .body(AsyncBody::from(bytes))
                            .map_err(anyhow::Error::from),
                        Err(e) => Err(anyhow::Error::from(e)),
                    }
                }
                Err(e) => Err(anyhow::anyhow!("{e}")),
            };
            let _gone = tx.send_blocking(result);
        });
        Box::pin(async move { rx.recv().await.map_err(anyhow::Error::from)? })
    }
}

#[cfg(test)]
mod probe {
    use super::*;
    #[test]
    #[ignore]
    fn fetches_https() {
        let c = UreqClient::new();
        let req = Request::get("https://static.klipy.com/ii/d7aec6f6f171607374b2065c836f92f4/1e/52/4DWGCnbv.gif").body(AsyncBody::empty()).unwrap();
        let res = smol::block_on(c.send(req));
        match res {
            Ok(r) => println!("status {}", r.status()),
            Err(e) => println!("error {e:#}"),
        }
    }
}
