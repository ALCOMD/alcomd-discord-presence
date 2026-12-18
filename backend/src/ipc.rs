//! Bounded local transport for Discord desktop. Nothing is routed through Core.
use std::io::ErrorKind;
use std::time::Duration;
use tokio::runtime::{Builder, Runtime};
use tokio::time::timeout;

#[cfg(windows)]
type Stream = tokio::net::windows::named_pipe::NamedPipeClient;
#[cfg(unix)]
type Stream = tokio::net::UnixStream;

const IO_TIMEOUT: Duration = Duration::from_millis(125);

#[derive(Debug)]
pub(super) enum Error {
    InvalidArgument,
    PeerClosed,
    ResourceLimit,
    TimedOut,
    Unavailable,
    Transport,
}

pub(super) struct Desktop {
    stream: Stream,
    runtime: Runtime,
}

#[cfg(windows)]
async fn open() -> Result<Stream, Error> {
    use tokio::net::windows::named_pipe::ClientOptions;

    (0..10)
        .find_map(|index| {
            ClientOptions::new()
                .open(format!(r"\\.\pipe\discord-ipc-{index}"))
                .ok()
        })
        .ok_or(Error::Unavailable)
}

#[cfg(unix)]
async fn open() -> Result<Stream, Error> {
    use std::path::PathBuf;
    let root = ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"]
        .into_iter()
        .filter_map(std::env::var_os)
        .map(PathBuf::from)
        .find(|path| path.is_absolute())
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    for index in 0..10 {
        let path = root.join(format!("discord-ipc-{index}"));
        if let Ok(stream) = Stream::connect(path).await {
            return Ok(stream);
        }
    }
    Err(Error::Unavailable)
}

impl Desktop {
    pub(super) fn connect() -> Result<Self, Error> {
        let runtime = Builder::new_current_thread()
            .enable_io()
            .enable_time()
            .build()
            .map_err(|_| Error::ResourceLimit)?;
        let stream = runtime
            .block_on(async { timeout(IO_TIMEOUT, open()).await })
            .map_err(|_| Error::TimedOut)??;
        Ok(Self { stream, runtime })
    }

    pub(super) fn write(&self, mut bytes: &[u8]) -> Result<(), Error> {
        self.runtime
            .block_on(async {
                timeout(IO_TIMEOUT, async {
                    while !bytes.is_empty() {
                        self.stream.writable().await.map_err(|_| Error::Transport)?;
                        match self.stream.try_write(bytes) {
                            Ok(0) => return Err(Error::PeerClosed),
                            Ok(written) => bytes = &bytes[written..],
                            Err(error) if error.kind() == ErrorKind::WouldBlock => continue,
                            Err(_) => return Err(Error::Transport),
                        }
                    }
                    Ok(())
                })
                .await
            })
            .map_err(|_| Error::TimedOut)?
    }

    pub(super) fn read(&self, bytes: &mut [u8]) -> Result<usize, Error> {
        self.runtime
            .block_on(async {
                timeout(IO_TIMEOUT, async {
                    loop {
                        self.stream.readable().await.map_err(|_| Error::Transport)?;
                        match self.stream.try_read(bytes) {
                            Ok(0) => return Err(Error::PeerClosed),
                            Ok(count) => return Ok(count),
                            Err(error) if error.kind() == ErrorKind::WouldBlock => continue,
                            Err(_) => return Err(Error::Transport),
                        }
                    }
                })
                .await
            })
            .map_err(|_| Error::TimedOut)?
    }
}
