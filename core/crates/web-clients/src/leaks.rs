//! Whether a password is in the public lists of leaked ones, from haveibeenpwned.com. Only the first
//! five characters of its SHA-1 are sent; about a thousand passwords share them.

use sha1::{Digest, Sha1};
use std::time::Duration;

const SERVICE: &str = "https://api.pwnedpasswords.com";

#[derive(Debug, thiserror::Error)]
pub enum LeakError {
    #[error("haveibeenpwned.com cannot be reached")]
    Offline,
    #[error("haveibeenpwned.com answered with error {0}")]
    Refused(u16),
}

pub struct LeakCheck {
    http: reqwest::Client,
    base: String,
}
impl Default for LeakCheck {
    fn default() -> Self {
        Self::at(SERVICE)
    }
}

impl LeakCheck {
    pub fn at(base: &str) -> Self {
        Self { http: reqwest::Client::new(), base: base.into() }
    }

    pub async fn times(&self, password: &str) -> Result<u64, LeakError> {
        let hash = hex::encode_upper(Sha1::digest(password));
        let (start, rest) = hash.split_at(5);
        // Padding hides from the size of the answer which list was asked for.
        let request = self.http.get(format!("{}/range/{start}", self.base)).header("Add-Padding", "true").timeout(Duration::from_secs(20));
        let work = async move {
            let r = request.send().await.map_err(|_| LeakError::Offline)?;
            if !r.status().is_success() {
                return Err(LeakError::Refused(r.status().as_u16()));
            }
            r.text().await.map_err(|_| LeakError::Offline)
        };
        // In a browser everything runs on one thread.
        #[cfg(target_arch = "wasm32")]
        let work = send_wrapper::SendWrapper::new(work);
        Ok(find(&work.await?, rest))
    }
}

fn find(list: &str, rest: &str) -> u64 {
    list.lines().filter_map(|l| l.trim().split_once(':')).find(|(h, _)| h.eq_ignore_ascii_case(rest)).map_or(0, |(_, n)| n.parse().unwrap_or(1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn asks_with_five_characters_only() {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let check = LeakCheck::at(&format!("http://{}", l.local_addr().unwrap()));
        let server = tokio::spawn(async move {
            let mut asked = vec![];
            for _ in 0..3 {
                let (mut s, _) = l.accept().await.unwrap();
                let mut buf = [0; 4096];
                let n = s.read(&mut buf).await.unwrap();
                asked.push(String::from_utf8_lossy(&buf[..n]).into_owned());
                let status = if asked.len() == 3 { "503 X" } else { "200 OK" };
                let body = "003D68EB55068C33ACE09247EE4C639306B:29\r\n1E4C9B93F3F0682250B6CF8331B7EE68FD8:52256179\r\n1E4C9B93F3F0682250B6CF8331B7EE68FD9:0";
                s.write_all(format!("HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
            }
            asked
        });
        assert_eq!(check.times("password").await.unwrap(), 52256179);
        assert_eq!(check.times("another one").await.unwrap(), 0);
        assert!(matches!(check.times("x").await, Err(LeakError::Refused(503))));
        let asked = server.await.unwrap();
        assert!(asked[0].starts_with("GET /range/5BAA6 HTTP/1.1") && asked[0].to_lowercase().contains("add-padding: true"), "{}", asked[0]);
        assert!(!asked[0].contains("1E4C9B93"));
    }
}
