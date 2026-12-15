//! What `engine health` and `engine reload` ask a running service, from the same machine.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use crate::{Error, Result};

/// Asks the service at `address` its health: `Ok` when it answers 200 within 2 s.
pub fn health(address: &str) -> Result<()> {
    ask(address, "GET /v1/health", Duration::from_secs(2)).map(|_| ())
}

/// Asks the service at `address` to read its files again, and returns its new versions. Loading
/// takes some 20 s on Toulouse: 5 min allowed.
pub fn reload(address: &str) -> Result<String> {
    ask(address, "POST /v1/reload", Duration::from_secs(300))
}

/// Sends `request` (method and path, no body) to the service at `address` and returns the body of
/// its answer when its status is 200. A plain HTTP/1.0 request on a socket: the only client the
/// engine needs, so no HTTP client crate.
fn ask(address: &str, request: &str, timeout: Duration) -> Result<String> {
    let error = |e: std::io::Error| Error(format!("{address}: {e}"));
    let socket = address
        .to_socket_addrs()
        .map_err(error)?
        .next()
        .ok_or(Error(format!("{address}: no address")))?;
    let mut stream = TcpStream::connect_timeout(&socket, Duration::from_secs(2)).map_err(error)?;
    stream.set_read_timeout(Some(timeout)).map_err(error)?;
    // HTTP/1.0: the service closes the connection after its answer, which ends the read
    stream
        .write_all(format!("{request} HTTP/1.0\r\nContent-Length: 0\r\n\r\n").as_bytes())
        .map_err(error)?;
    let mut answer = String::new();
    stream
        .take(64 * 1024)
        .read_to_string(&mut answer)
        .map_err(error)?;
    let status = answer.lines().next().unwrap_or("");
    let body = answer.split_once("\r\n\r\n").map_or("", |(_, body)| body);
    match status.split_whitespace().nth(1) {
        Some("200") => Ok(body.to_string()),
        _ => Err(Error(format!("{address}: {status} {body}"))),
    }
}
