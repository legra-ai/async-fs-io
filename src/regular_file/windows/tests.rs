//! What the server of a named pipe may do with a client that `open_handle`
//! connected.
use std::fs::{
    File,
    OpenOptions,
};
use std::io::{
    self,
    Write as _,
};
use std::os::windows::io::AsRawHandle as _;
use std::path::Path;

use tokio::io::AsyncReadExt as _;
use tokio::net::windows::named_pipe::{
    NamedPipeServer,
    ServerOptions,
};
use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::Security::{
    GetTokenInformation,
    RevertToSelf,
    SECURITY_IMPERSONATION_LEVEL,
    SecurityIdentification,
    SecurityImpersonation,
    TOKEN_QUERY,
    TokenImpersonationLevel,
};
use windows_sys::Win32::System::Pipes::ImpersonateNamedPipeClient;
use windows_sys::Win32::System::Threading::{
    GetCurrentThread,
    OpenThreadToken,
};

use super::RegularFileOpen;

/// One pipe with a server in this process.
struct Pipe {
    name: String,
    server: NamedPipeServer,
}

impl Pipe {
    fn create(label: &str) -> Self {
        let name = format!(r"\\.\pipe\async-fs-io-{label}-{}", std::process::id());
        let server = ServerOptions::new()
            .first_pipe_instance(true)
            .create(&name)
            .expect("pipe server");
        Self { name, server }
    }

    fn path(&self) -> &Path {
        Path::new(&self.name)
    }

    /// The impersonation level the server gets for its connected client.
    ///
    /// The thread takes the client's token only to read its level and gives
    /// it back before anything else happens.
    fn level_of_client(&self) -> io::Result<SECURITY_IMPERSONATION_LEVEL> {
        // SAFETY: the pipe handle is open and owned by `self.server`.
        if unsafe { ImpersonateNamedPipeClient(self.server.as_raw_handle() as _) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut token = std::ptr::null_mut();
        // SAFETY: the pseudo handle of this thread is always valid and
        // `token` is a place for one handle.
        let opened = unsafe { OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, 1, &mut token) };
        let open_error = io::Error::last_os_error();
        // SAFETY: no arguments; ends the impersonation started above.
        assert_ne!(
            unsafe { RevertToSelf() },
            0,
            "the thread must get its own token back"
        );
        if opened == 0 {
            return Err(open_error);
        }
        let mut level: SECURITY_IMPERSONATION_LEVEL = -1;
        let mut length = 0_u32;
        // SAFETY: `token` was opened above; `level` has the size passed.
        let read = unsafe {
            GetTokenInformation(
                token,
                TokenImpersonationLevel,
                (&raw mut level).cast(),
                size_of::<SECURITY_IMPERSONATION_LEVEL>() as u32,
                &mut length,
            )
        };
        let read_error = io::Error::last_os_error();
        // SAFETY: `token` is open and closed once.
        unsafe { CloseHandle(token) };
        if read == 0 {
            return Err(read_error);
        }
        Ok(level)
    }

    /// Connect a client and return the level the server gets for it.
    async fn level_for(&self, client: io::Result<File>) -> (File, SECURITY_IMPERSONATION_LEVEL) {
        let client = client.expect("the client end opens");
        self.server
            .connect()
            .await
            .expect("the server sees the client");
        let level = self.level_of_client().expect("the level of the client");
        (client, level)
    }
}

#[tokio::test]
async fn the_server_of_a_pipe_cannot_act_as_the_opening_process() {
    let pipe = Pipe::create("identification");
    let request = RegularFileOpen::new(pipe.path());
    let (client, level) = pipe.level_for(request.open_handle()).await;
    assert_eq!(level, SecurityIdentification);
    assert!(RegularFileOpen::admit(client).unwrap().is_none());
}

/// The control: an ordinary open gives the server the impersonation level.
/// Windows lets a server use that level only after it has read from the
/// pipe, so this client writes one byte.
#[tokio::test]
async fn an_ordinary_open_lets_the_server_of_a_pipe_impersonate() {
    let mut pipe = Pipe::create("impersonation");
    let mut client = OpenOptions::new()
        .read(true)
        .write(true)
        .open(pipe.path())
        .expect("the client end opens");
    pipe.server
        .connect()
        .await
        .expect("the server sees the client");
    client.write_all(b"x").expect("the client writes");
    let mut byte = [0_u8; 1];
    pipe.server
        .read_exact(&mut byte)
        .await
        .expect("the server reads");
    assert_eq!(pipe.level_of_client().unwrap(), SecurityImpersonation);
    drop(client);
}
