//! One Unix socket per locked editor project. All clients must run as the
//! editor's user. The path is derived from directory identity, never project
//! contents. No TCP listener, global active-project selection or file RPCs.
use super::*;
use std::{
    io::{BufReader, Read},
    os::unix::{
        fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::PathBuf,
    time::{Duration, Instant},
};

const LIMIT: usize = 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(20);

fn socket_path(project: &Path) -> io::Result<PathBuf> {
    let uid = fs::metadata("/proc/self")?.uid();
    let dir = glib::user_runtime_dir().join(format!("dogsc-{uid}"));
    match fs::DirBuilder::new().mode(0o700).create(&dir) {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
        result => result?,
    }
    let info = fs::symlink_metadata(&dir)?;
    if !info.is_dir() || info.uid() != uid || info.mode() & 0o077 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "MCP 会话目录权限不安全",
        ));
    }
    let project = project.metadata()?;
    Ok(dir.join(format!("{:x}-{:x}.sock", project.dev(), project.ino())))
}

pub(crate) struct Listener {
    source: Option<glib::SourceId>,
}

impl Drop for Listener {
    fn drop(&mut self) {
        if let Some(source) = self.source.take() {
            source.remove();
        }
    }
}

struct Peer {
    id: u64,
    socket: UnixStream,
    input: Vec<u8>,
    output: Vec<u8>,
    sent: usize,
    active: Instant,
}

impl Peer {
    // One request at a time. Limit work per tick and never let a stalled
    // stdio client block GTK or accumulate arbitrary amounts of input.
    fn poll(&mut self, call: &mut impl FnMut(u64, &Value) -> Result<Value>) -> io::Result<bool> {
        if !self.output.is_empty() {
            let n = self.socket.write(&self.output[self.sent..])?;
            self.sent += n;
            if self.sent == self.output.len() {
                self.output.clear();
                self.sent = 0;
            }
            return Ok(n > 0);
        }
        let mut block = [0; 32768];
        let n = self.socket.read(&mut block)?;
        if n == 0 || self.input.len() + n > LIMIT {
            return Ok(false);
        }
        self.input.extend_from_slice(&block[..n]);
        if self.input.ends_with(b"\n") {
            let params = serde_json::from_slice(&self.input)?;
            self.input.clear();
            self.output = serde_json::to_vec(&call(self.id, &params))?;
            self.output.push(b'\n');
        }
        Ok(true)
    }
}

/// Caller holds an exclusive directory lock until this listener is dropped.
pub(crate) fn listen(
    project: &Path,
    mut call: impl FnMut(u64, &Value) -> Result<Value> + 'static,
) -> io::Result<Listener> {
    let mut endpoint = Endpoint::bind(project)?;
    let source = glib::timeout_add_local(Duration::from_millis(30), move || {
        endpoint.poll(&mut call);
        glib::ControlFlow::Continue
    });
    Ok(Listener {
        source: Some(source),
    })
}

/// Nonblocking transport usable from either desktop event loop.
pub(crate) struct Endpoint {
    path: PathBuf,
    listener: UnixListener,
    next: u64,
    peers: Vec<Peer>,
}
impl Drop for Endpoint {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}
impl Endpoint {
    pub(crate) fn bind(project: &Path) -> io::Result<Self> {
        let path = socket_path(project)?;
        if fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_socket()) {
            fs::remove_file(&path)?; // stale socket left by an unclean exit
        }
        let listener = UnixListener::bind(&path)?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
        listener.set_nonblocking(true)?;

        Ok(Self {
            path,
            listener,
            next: 0,
            peers: vec![],
        })
    }
    pub(crate) fn poll(&mut self, mut call: impl FnMut(u64, &Value) -> Result<Value>) {
        let Self {
            listener,
            peers,
            next,
            ..
        } = self;
        if let Ok((socket, _)) = listener.accept() {
            if peers.len() < 8 && socket.set_nonblocking(true).is_ok() {
                *next += 1;
                peers.push(Peer {
                    id: *next,
                    socket,
                    input: vec![],
                    output: vec![],
                    sent: 0,
                    active: Instant::now(),
                });
            }
        }
        peers.retain_mut(|peer| match peer.poll(&mut call) {
            Ok(keep) => {
                peer.active = Instant::now();
                keep
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                (peer.input.is_empty() && peer.output.is_empty()) || peer.active.elapsed() < TIMEOUT
            }
            Err(_) => false,
        });
    }
}

/// Scoped to this connection. Never replay a request after a disconnect or
/// silently switch to editing the saved project if the user closes the window.
pub(crate) struct Client(Option<BufReader<UnixStream>>);

impl Client {
    pub(crate) fn connect(project: &Path) -> io::Result<Self> {
        let stream = UnixStream::connect(socket_path(project)?)?;
        stream.set_read_timeout(Some(TIMEOUT))?;
        stream.set_write_timeout(Some(TIMEOUT))?;
        Ok(Self(Some(BufReader::new(stream))))
    }

    pub(crate) fn call(&mut self, params: &Value) -> Result<Value> {
        let mut request = serde_json::to_vec(params).map_err(|e| e.to_string())?;
        request.push(b'\n');
        if request.len() > LIMIT {
            return Err("实时 MCP 请求超过 1 MiB".into());
        }
        let mut socket = self.0.take().ok_or("剪辑台连接已断开，请重新启动 MCP")?;
        let error = |e: io::Error| format!("剪辑台连接中断，请先检查工程变更 · {e}");
        socket.get_mut().write_all(&request).map_err(error)?;
        let mut response = Vec::new();
        socket
            .by_ref()
            .take(16 * LIMIT as u64)
            .read_until(b'\n', &mut response)
            .map_err(error)?;
        if !response.ends_with(b"\n") {
            return Err("剪辑台已关闭或响应过大，请重新连接".into());
        }
        let result =
            serde_json::from_slice::<Result<Value>>(&response).map_err(|e| e.to_string())?;
        self.0 = Some(socket);
        result
    }
}
