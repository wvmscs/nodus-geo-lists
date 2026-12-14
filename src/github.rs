// SPDX-FileCopyrightText: 2026 William VITAL, FR (wvmscs)
// SPDX-License-Identifier: GPL-3.0-or-later

//! Sends the sorted lists to the publication repository as one commit, with GitHub's API
//! (no git, no gh on the server): reference of the branch, its tree, a new tree with the
//! files, a commit, then the branch moved to it.

use anyhow::{bail, Context, Result};
use serde_json::{json, Value};

use crate::config::Publish;

/// The answer of [`GitHub::access`].
pub struct Access {
    /// HTTP status of the answer.
    pub status: u16,
    /// The token may write to the repository.
    pub push: bool,
    /// The server's clock (`Date`), in seconds since 1970.
    pub server_time: Option<i64>,
}

pub struct GitHub {
    http: reqwest::Client,
    api: String,
    repo: String,
    token: String,
}

impl GitHub {
    /// `token`: GH_TOKEN of the environment, Contents read/write on the repository.
    pub fn new(publish: &Publish, token: String) -> Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent(concat!("geo-lists/", env!("CARGO_PKG_VERSION")))
            .timeout(std::time::Duration::from_secs(60))
            .build()?;
        Ok(GitHub {
            http,
            api: publish.api.trim_end_matches('/').to_owned(),
            repo: publish.repository.clone(),
            token,
        })
    }

    async fn call(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<Value> {
        let url = format!("{}/repos/{}/{path}", self.api, self.repo);
        let mut req = self
            .http
            .request(method.clone(), &url)
            .bearer_auth(&self.token)
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28");
        if let Some(b) = body {
            req = req.json(&b);
        }
        let resp = req
            .send()
            .await
            .with_context(|| format!("{method} {path}"))?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            let why = match status.as_u16() {
                401 => " (the token is wrong or expired)",
                403 | 404 => " (the token cannot write to this repository: it needs Contents read/write on it)",
                _ => "",
            };
            bail!("GitHub {method} {path}: {status}{why}");
        }
        Ok(serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    /// What the token may do on the repository, and the server's clock: `GET
    /// /repos/{owner}/{repo}` (`permissions.push`; the `Date` header). An empty token asks
    /// without one: the clock only.
    pub async fn access(&self) -> Result<Access> {
        let url = format!("{}/repos/{}", self.api, self.repo);
        let mut req = self
            .http
            .get(&url)
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28");
        if !self.token.is_empty() {
            req = req.bearer_auth(&self.token);
        }
        let resp = req.send().await.with_context(|| format!("GET {url}"))?;
        let status = resp.status();
        let server_time = resp
            .headers()
            .get(reqwest::header::DATE)
            .and_then(|d| d.to_str().ok())
            .and_then(|d| httpdate::parse_http_date(d).ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64);
        let body: Value =
            serde_json::from_str(&resp.text().await.unwrap_or_default()).unwrap_or(Value::Null);
        let push = status.is_success() && body["permissions"]["push"].as_bool() == Some(true);
        Ok(Access {
            status: status.as_u16(),
            push,
            server_time,
        })
    }

    /// One commit on `branch` with `files` (path in the repository, text). Returns the
    /// commit's id.
    pub async fn commit(
        &self,
        branch: &str,
        files: &[(String, String)],
        message: &str,
        author: (&str, &str),
    ) -> Result<String> {
        let head = self
            .call(
                reqwest::Method::GET,
                &format!("git/ref/heads/{branch}"),
                None,
            )
            .await?;
        let parent = head["object"]["sha"]
            .as_str()
            .context("branch without a commit")?
            .to_owned();
        let commit = self
            .call(reqwest::Method::GET, &format!("git/commits/{parent}"), None)
            .await?;
        let base_tree = commit["tree"]["sha"]
            .as_str()
            .context("commit without a tree")?;
        let entries: Vec<Value> = files
            .iter()
            .map(|(path, content)| json!({"path": path, "mode": "100644", "type": "blob", "content": content}))
            .collect();
        let tree = self
            .call(
                reqwest::Method::POST,
                "git/trees",
                Some(json!({"base_tree": base_tree, "tree": entries})),
            )
            .await?;
        let tree = tree["sha"].as_str().context("no tree id")?;
        let new = self
            .call(
                reqwest::Method::POST,
                "git/commits",
                Some(json!({
                    "message": message,
                    "tree": tree,
                    "parents": [parent],
                    "author": {"name": author.0, "email": author.1},
                })),
            )
            .await?;
        let id = new["sha"].as_str().context("no commit id")?.to_owned();
        self.call(
            reqwest::Method::PATCH,
            &format!("git/refs/heads/{branch}"),
            Some(json!({"sha": id, "force": false})),
        )
        .await?;
        Ok(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;

    /// A fake GitHub: answers the five calls of a commit, records what it received.
    fn fake(answers: Vec<&'static str>) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            let mut seen = Vec::new();
            for answer in answers {
                let (stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                let mut len = 0;
                loop {
                    let mut h = String::new();
                    reader.read_line(&mut h).unwrap();
                    if h.trim().is_empty() {
                        break;
                    }
                    if let Some(v) = h.to_lowercase().strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; len];
                reader.read_exact(&mut body).unwrap();
                seen.push(format!(
                    "{} {}",
                    first.trim(),
                    String::from_utf8(body).unwrap()
                ));
                let mut s = stream;
                write!(
                    s,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                    answer.len()
                )
                .unwrap();
            }
            seen
        });
        (format!("http://{addr}"), handle)
    }

    #[tokio::test]
    async fn one_commit_with_every_file() {
        let (api, server) = fake(vec![
            r#"{"object":{"sha":"c0"}}"#,
            r#"{"tree":{"sha":"t0"}}"#,
            r#"{"sha":"t1"}"#,
            r#"{"sha":"c1"}"#,
            r#"{}"#,
        ]);
        let publish = Publish {
            api,
            repository: "o/r".into(),
            branch: "main".into(),
            directory: "geohash".into(),
            author_name: "geo-lists".into(),
            author_email: "a@b".into(),
        };
        let gh = GitHub::new(&publish, "tok".into()).unwrap();
        let files = vec![
            ("geohash/ios.csv".to_owned(), "a,1,2\n".to_owned()),
            ("geohash/manifest.json".to_owned(), "{}\n".to_owned()),
        ];
        let id = gh
            .commit("main", &files, "msg", ("geo-lists", "a@b"))
            .await
            .unwrap();
        assert_eq!(id, "c1");
        let seen = server.join().unwrap();
        assert!(seen[0].starts_with("GET /repos/o/r/git/ref/heads/main "));
        assert!(seen[1].starts_with("GET /repos/o/r/git/commits/c0 "));
        assert!(seen[2].starts_with("POST /repos/o/r/git/trees "));
        assert!(seen[2].contains(r#""base_tree":"t0""#) && seen[2].contains("geohash/ios.csv"));
        assert!(seen[3].contains(r#""parents":["c0"]"#) && seen[3].contains(r#""tree":"t1""#));
        assert!(seen[4].starts_with("PATCH /repos/o/r/git/refs/heads/main "));
        assert!(seen[4].contains(r#""sha":"c1""#));
    }
}
