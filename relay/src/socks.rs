//! The door of the relay: a small SOCKS5 server on this computer, as in RFC 1928 and RFC 1929.
//!
//! Every program of this computer can reach it, so it wants a password that only the browser knows.
//! The user name says for which website in a tab a connection is. Two of them never share a way.

use std::future::Future;
use std::io;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::sync::Arc;
use std::time::Duration;

use aws_lc_rs::constant_time::verify_slices_are_equal;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, copy_bidirectional};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;

const VERSION: u8 = 5;
const LOGIN_VERSION: u8 = 1;
const BY_PASSWORD: u8 = 2;
const NO_WAY_IN: u8 = 0xff;
const CONNECT: u8 = 1;
const V4: u8 = 1;
const NAME: u8 = 3;
const V6: u8 = 4;
/// How long the browser may take to say where it wants to go.
const PATIENCE: Duration = Duration::from_secs(10);

/// Why a connection doesn't come about, as SOCKS5 numbers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Refusal {
    Failed = 1,
    NotAllowed = 2,
    Unreachable = 4,
    Refused = 5,
    TimedOut = 6,
    UnknownCommand = 7,
    UnknownAddress = 8,
}

/// Opens the connections. `group` is the same for everything that belongs to one website in a tab.
pub trait Carrier: Send + Sync + 'static {
    type Stream: AsyncRead + AsyncWrite + Unpin + Send;

    fn open(
        &self,
        host: &str,
        port: u16,
        group: &str,
    ) -> impl Future<Output = Result<Self::Stream, Refusal>> + Send;
}

/// Lets in whoever knows the password, until the program ends.
pub async fn serve(door: TcpListener, password: String, carrier: Arc<impl Carrier>) {
    let password: Arc<str> = password.into();
    loop {
        let Ok((stream, _)) = door.accept().await else {
            // There may be too many open connections. That passes.
            tokio::time::sleep(Duration::from_millis(100)).await;
            continue;
        };
        let (password, carrier) = (password.clone(), carrier.clone());
        tokio::spawn(async move {
            // Whoever is at the other end notices that the connection is gone.
            let _ = guide(stream, &password, &*carrier).await;
        });
    }
}

struct Wish {
    host: String,
    port: u16,
    group: String,
}

async fn guide(mut stream: TcpStream, password: &str, carrier: &impl Carrier) -> io::Result<()> {
    stream.set_nodelay(true)?;
    let wish = timeout(PATIENCE, listen(&mut stream, password)).await??;
    let opened = match wish {
        Ok(Wish { host, port, group }) => carrier.open(&host, port, &group).await,
        Err(refusal) => Err(refusal),
    };
    match opened {
        Ok(mut other) => {
            answer(&mut stream, 0).await?;
            copy_bidirectional(&mut stream, &mut other).await.map(drop)
        }
        Err(refusal) => answer(&mut stream, refusal as u8).await,
    }
}

/// Says how it went. The address in the answer is empty, because nobody needs it.
async fn answer(stream: &mut TcpStream, code: u8) -> io::Result<()> {
    stream.write_all(&[VERSION, code, 0, V4, 0, 0, 0, 0, 0, 0]).await
}

/// Reads who is there and where they want to go. The first error ends the conversation, and the
/// second one gets an answer.
async fn listen(stream: &mut TcpStream, password: &str) -> io::Result<Result<Wish, Refusal>> {
    let stop = |why: &str| Err(io::Error::new(io::ErrorKind::InvalidData, why));
    if stream.read_u8().await? != VERSION {
        return stop("this isn't SOCKS5");
    }
    let ways = read_some(stream).await?;
    if !ways.contains(&BY_PASSWORD) {
        stream.write_all(&[VERSION, NO_WAY_IN]).await?;
        return stop("no password");
    }
    stream.write_all(&[VERSION, BY_PASSWORD]).await?;

    if stream.read_u8().await? != LOGIN_VERSION {
        return stop("this isn't a login");
    }
    let (group, given) = (read_some(stream).await?, read_some(stream).await?);
    let is_right = verify_slices_are_equal(&given, password.as_bytes()).is_ok();
    stream.write_all(&[LOGIN_VERSION, u8::from(!is_right)]).await?;
    if !is_right {
        return stop("a wrong password");
    }

    let [version, command, _, kind] = read(stream).await?;
    if version != VERSION {
        return stop("this isn't SOCKS5");
    }
    let host = match kind {
        V4 => Some(Ipv4Addr::from(read(stream).await?).to_string()),
        V6 => Some(Ipv6Addr::from(read::<16>(stream).await?).to_string()),
        NAME => String::from_utf8(read_some(stream).await?).ok(),
        _ => None,
    };
    let Some(host) = host else { return Ok(Err(Refusal::UnknownAddress)) };
    let port = u16::from_be_bytes(read(stream).await?);
    if command != CONNECT {
        return Ok(Err(Refusal::UnknownCommand));
    }
    Ok(Ok(Wish { host, port, group: String::from_utf8_lossy(&group).into_owned() }))
}

async fn read<const LENGTH: usize>(stream: &mut TcpStream) -> io::Result<[u8; LENGTH]> {
    let mut bytes = [0; LENGTH];
    stream.read_exact(&mut bytes).await?;
    Ok(bytes)
}

/// Reads a number and then that many bytes.
async fn read_some(stream: &mut TcpStream) -> io::Result<Vec<u8>> {
    let length = stream.read_u8().await?;
    let mut bytes = vec![0; length.into()];
    stream.read_exact(&mut bytes).await?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;

    use tokio::io::{DuplexStream, duplex};

    use super::*;

    const SECRET: &str = "a long secret";

    /// Says where someone wants to go, and then repeats what they say.
    struct Echo;

    impl Carrier for Echo {
        type Stream = DuplexStream;

        async fn open(&self, host: &str, port: u16, group: &str) -> Result<DuplexStream, Refusal> {
            if host == "nowhere.example" {
                return Err(Refusal::Unreachable);
            }
            let (here, mut there) = duplex(1024);
            let hello = format!("{group} to {host}:{port}\n");
            tokio::spawn(async move {
                there.write_all(hello.as_bytes()).await.unwrap();
                let (mut read, mut write) = tokio::io::split(there);
                let _ = tokio::io::copy(&mut read, &mut write).await;
            });
            Ok(here)
        }
    }

    async fn door() -> SocketAddr {
        let door = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let address = door.local_addr().unwrap();
        tokio::spawn(serve(door, SECRET.to_owned(), Arc::new(Echo)));
        address
    }

    fn login(user: &str, password: &str) -> Vec<u8> {
        let mut bytes = vec![5, 2, 0, 2, 1];
        for word in [user, password] {
            bytes.push(word.len() as u8);
            bytes.extend(word.as_bytes());
        }
        bytes
    }

    fn wish(command: u8, host: &str) -> Vec<u8> {
        let mut bytes = vec![5, command, 0, 3, host.len() as u8];
        bytes.extend(host.as_bytes());
        bytes.extend(443_u16.to_be_bytes());
        bytes
    }

    async fn say(address: SocketAddr, words: &[u8], length: usize) -> Vec<u8> {
        let mut stream = TcpStream::connect(address).await.unwrap();
        stream.write_all(words).await.unwrap();
        let mut answer = vec![0; length];
        let mut read = 0;
        while read < length {
            match stream.read(&mut answer[read..]).await {
                Ok(0) | Err(_) => break,
                Ok(more) => read += more,
            }
        }
        answer.truncate(read);
        answer
    }

    #[tokio::test]
    async fn a_connection_goes_where_it_should() {
        let address = door().await;
        let mut words = login("news.example", SECRET);
        words.extend(wish(1, "cdn.example"));
        words.extend(b"hello");
        let mut expected = vec![5, 2, 1, 0, 5, 0, 0, 1, 0, 0, 0, 0, 0, 0];
        expected.extend(b"news.example to cdn.example:443\nhello");
        assert_eq!(say(address, &words, expected.len()).await, expected);

        let mut words = login("news.example", SECRET);
        words.extend([5, 1, 0, 1, 192, 0, 2, 7, 0, 80]);
        expected.truncate(14);
        expected.extend(b"news.example to 192.0.2.7:80\n");
        assert_eq!(say(address, &words, expected.len()).await, expected);
    }

    #[tokio::test]
    async fn nobody_gets_in_without_the_password() {
        let address = door().await;
        assert_eq!(say(address, &[5, 1, 0], 99).await, [5, 0xff]);
        for password in ["", "a long secreT", "a long secret "] {
            // Without a wish: Windows throws the answer away if the relay closes the connection before
            // it has read everything.
            let words = login("news.example", password);
            assert_eq!(say(address, &words, 99).await, [5, 2, 1, 1], "{password}");
        }
        assert_eq!(say(address, b"GET / HTTP/1.1\r\n\r\n", 99).await, b"");
    }

    #[tokio::test]
    async fn a_refusal_says_why() {
        let address = door().await;
        for (wish, code) in [
            (wish(1, "nowhere.example"), 4),
            (wish(2, "cdn.example"), 7),
            (vec![5, 1, 0, 9], 8),
            (vec![5, 1, 0, 3, 2, 0xff, 0xfe], 8),
        ] {
            let mut words = login("news.example", SECRET);
            words.extend(wish);
            assert_eq!(say(address, &words, 99).await.get(5), Some(&code));
        }
    }
}
