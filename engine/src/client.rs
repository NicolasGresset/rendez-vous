//! What `engine health` asks a running service, from the same machine.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use crate::{Error, Result};

/// How long the service has to accept the connection, then to answer.
const TIMEOUT: Duration = Duration::from_secs(2);

/// Asks the service at `address` its health: `Ok` when it answers 200. A plain HTTP/1.0 request on
/// a socket, so no HTTP client crate.
pub fn health(address: &str) -> Result<()> {
    let error = |e: std::io::Error| Error(format!("{address}: {e}"));
    let socket = address
        .to_socket_addrs()
        .map_err(error)?
        .next()
        .ok_or(Error(format!("{address}: no address")))?;
    let mut stream = TcpStream::connect_timeout(&socket, TIMEOUT).map_err(error)?;
    stream.set_read_timeout(Some(TIMEOUT)).map_err(error)?;
    // HTTP/1.0: the service closes the connection after its answer, which ends the read
    stream
        .write_all(b"GET /v1/health HTTP/1.0\r\n\r\n")
        .map_err(error)?;
    let mut answer = String::new();
    stream
        .take(64 * 1024)
        .read_to_string(&mut answer)
        .map_err(error)?;
    let status = answer.lines().next().unwrap_or("");
    match status.split_whitespace().nth(1) {
        Some("200") => Ok(()),
        _ => Err(Error(format!("{address}: {status}"))),
    }
}
