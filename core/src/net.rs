//! The one place where Brisa builds its HTTP clients (feeds, pages,
//! images, updates, AI), so the TLS choice lives here and nowhere else.
//!
//! TLS is rustls with the aws-lc-rs provider (reqwest 0.13, feature
//! `rustls`): TLS 1.3 offers the hybrid post-quantum key exchange
//! **X25519MLKEM768** first, with a plain X25519 share alongside, so a
//! server that knows ML-KEM agrees on it (Anthropic, OpenAI, GitHub
//! downloads) and one that does not answers classically without an extra
//! round trip. Recorded traffic – AI keys, tokens – then stays closed even
//! to a later quantum computer. Certificates are checked by the operating
//! system (`rustls-platform-verifier`: Keychain, Windows certificate store,
//! the system's CA bundle on Linux), which also honours roots a company
//! adds for TLS inspection – and, unlike loading every root up front, costs
//! nothing at start.

use std::time::Duration;

/// Longest wait for a connection, unless a client says otherwise.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// A client builder with Brisa's user agent, `timeout` for a whole
/// request, [`CONNECT_TIMEOUT`] and the TLS described above. Callers add
/// their redirect rule and `https_only`.
pub fn builder(timeout: Duration) -> reqwest::blocking::ClientBuilder {
    reqwest::blocking::Client::builder()
        .user_agent(crate::user_agent())
        .timeout(timeout)
        .connect_timeout(CONNECT_TIMEOUT)
        .tls_backend_rustls()
        .tls_version_min(reqwest::tls::Version::TLS_1_2)
}

#[cfg(test)]
mod tests {
    use std::io::Read as _;
    use std::net::TcpListener;

    /// TLS group ids (IANA).
    const X25519MLKEM768: u16 = 0x11ec;
    const X25519: u16 = 0x001d;

    /// The key shares and supported groups a client offers in its
    /// ClientHello, read off a local socket – no real server, no network.
    fn offered_groups() -> (Vec<u16>, Vec<u16>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("https://{}/", listener.local_addr().unwrap());
        let client = super::builder(std::time::Duration::from_secs(5))
            .build()
            .unwrap();
        // The handshake cannot finish (nobody answers): the request fails,
        // the ClientHello has been sent by then.
        let request = std::thread::spawn(move || client.get(url).send().is_err());
        let (mut stream, _) = listener.accept().unwrap();
        let mut head = [0u8; 5];
        stream.read_exact(&mut head).unwrap();
        assert_eq!(head[0], 22, "TLS handshake record");
        let mut hello = vec![0u8; usize::from(u16::from_be_bytes([head[3], head[4]]))];
        stream.read_exact(&mut hello).unwrap();
        drop(stream);
        assert!(request.join().unwrap(), "request must fail");
        parse_client_hello(&hello)
    }

    /// (key share groups, supported groups) of a ClientHello message.
    fn parse_client_hello(m: &[u8]) -> (Vec<u16>, Vec<u16>) {
        assert_eq!(m[0], 1, "ClientHello");
        let u16_at = |i: usize| u16::from_be_bytes([m[i], m[i + 1]]);
        // type 1, length 3, version 2, random 32.
        let mut i = 4 + 2 + 32;
        i += 1 + usize::from(m[i]); // session id
        i += 2 + usize::from(u16_at(i)); // cipher suites
        i += 1 + usize::from(m[i]); // compression
        let end = i + 2 + usize::from(u16_at(i));
        i += 2;
        let (mut shares, mut supported) = (Vec::new(), Vec::new());
        while i + 4 <= end {
            let (kind, len) = (u16_at(i), usize::from(u16_at(i + 2)));
            let body = i + 4;
            match kind {
                // supported_groups: length, then ids.
                0x000a => {
                    let n = usize::from(u16_at(body));
                    supported = (0..n / 2).map(|k| u16_at(body + 2 + 2 * k)).collect();
                }
                // key_share: length, then (group, length, key) entries.
                0x0033 => {
                    let stop = body + 2 + usize::from(u16_at(body));
                    let mut j = body + 2;
                    while j + 4 <= stop {
                        shares.push(u16_at(j));
                        j += 4 + usize::from(u16_at(j + 2));
                    }
                }
                _ => {}
            }
            i = body + len;
        }
        (shares, supported)
    }

    #[test]
    fn bietet_hybrides_post_quanten_verfahren_zuerst_an() {
        let (shares, supported) = offered_groups();
        assert_eq!(shares.first(), Some(&X25519MLKEM768), "{shares:x?}");
        // Classic servers find their X25519 share right there.
        assert!(shares.contains(&X25519), "{shares:x?}");
        assert_eq!(supported.first(), Some(&X25519MLKEM768), "{supported:x?}");
    }
}
