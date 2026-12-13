use anyhow::Result;
use axum::extract::ws::{Message, WebSocket};
use portable_pty::{Child, CommandBuilder, PtySize, native_pty_system};
use serde::Deserialize;
use std::{io::Write, time::Duration};
use tokio::{sync::mpsc, time::timeout};

#[derive(Deserialize)]
struct Size {
    cols: u16,
    rows: u16,
}

fn decode_size(data: &str) -> Option<PtySize> {
    if data.len() > 128 {
        return None;
    }
    let Size { cols, rows } = serde_json::from_str(data).ok()?;
    ((2..=500).contains(&cols) && (2..=250).contains(&rows)).then_some(PtySize {
        cols,
        rows,
        ..Default::default()
    })
}

#[cfg(windows)]
fn shell() -> CommandBuilder {
    let dir = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let mut shell = CommandBuilder::new(
        std::path::PathBuf::from(dir).join(r"System32\WindowsPowerShell\v1.0\powershell.exe"),
    );
    shell.args(["-NoLogo", "-NoProfile"]);
    shell
}
#[cfg(unix)]
fn shell() -> CommandBuilder {
    let executable = std::env::var("SHELL")
        .ok()
        .filter(|s| s.starts_with('/'))
        .unwrap_or_else(|| "/bin/sh".into());
    let mut shell = CommandBuilder::new(executable);
    shell.arg("-i");
    shell.env("TERM", "xterm-256color");
    shell
}

enum Input {
    Resize(PtySize),
    Data(axum::body::Bytes),
}
struct Session {
    child: Option<Box<dyn Child + Send + Sync>>,
    input: mpsc::Sender<Input>,
    output: mpsc::Receiver<Vec<u8>>,
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            tokio::task::spawn_blocking(move || {
                if !matches!(child.try_wait(), Ok(Some(_))) {
                    let _ = child.kill();
                }
                let _ = child.wait();
            });
        }
    }
}
fn start() -> Result<Session> {
    let pair = native_pty_system().openpty(PtySize {
        cols: 96,
        rows: 28,
        ..Default::default()
    })?;
    let mut reader = pair.master.try_clone_reader()?;
    let mut writer = pair.master.take_writer()?;
    let mut cmd = shell();
    if let Some(d) = directories::BaseDirs::new() {
        cmd.cwd(d.home_dir());
    }
    let child = pair.slave.spawn_command(cmd)?;
    drop(pair.slave);
    let (send, output) = mpsc::channel(8);
    let (input, mut receive) = mpsc::channel(8);
    // PTY I/O is blocking. Bounded queues apply backpressure to both sides.
    std::thread::spawn(move || {
        let mut buf = [0u8; 16384];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 || send.blocking_send(buf[..n].to_vec()).is_err() {
                break;
            }
        }
    });
    std::thread::spawn(move || {
        while let Some(msg) = receive.blocking_recv() {
            let r = match msg {
                Input::Resize(size) => pair.master.resize(size),
                Input::Data(bytes) => writer.write_all(&bytes).map_err(Into::into),
            };
            if r.is_err() {
                break;
            }
        }
    });
    Ok(Session {
        child: Some(child),
        input,
        output,
    })
}

pub async fn run(mut socket: WebSocket) {
    let Ok(Ok(mut pty)) = tokio::task::spawn_blocking(start).await else {
        crate::web::close(&mut socket, 4500).await;
        return;
    };
    if socket.send(Message::Text("ready".into())).await.is_err() {
        return;
    }
    let idle = tokio::time::sleep(Duration::from_secs(900));
    tokio::pin!(idle);
    let mut poll = tokio::time::interval(Duration::from_millis(400));
    loop {
        tokio::select! {
            _=&mut idle=>break,
            _=poll.tick()=>{
                if !matches!(pty.child.as_mut().unwrap().try_wait(),Ok(None)){break}
            }
            frame=socket.recv()=>{
                let data=match frame{
                    Some(Ok(Message::Text(t)))=>match decode_size(&t){Some(size)=>Input::Resize(size),None=>break},
                    Some(Ok(Message::Binary(b)))=>Input::Data(b),
                    Some(Ok(Message::Ping(_)|Message::Pong(_)))=>continue,
                    _=>break
                };
                if !matches!(timeout(Duration::from_secs(10),pty.input.send(data)).await,Ok(Ok(()))){break}
                idle.as_mut().reset(tokio::time::Instant::now()+Duration::from_secs(900));
            }
            out=pty.output.recv()=>{
                let Some(b)=out else{break};
                if !matches!(timeout(Duration::from_secs(10),socket.send(Message::Binary(b.into()))).await,Ok(Ok(()))){break}
            }
        }
    }
}

#[cfg(test)]
#[test]
fn bounded_size() {
    assert!(decode_size(r#"{"cols":100,"rows":26}"#).is_some());
    assert!(decode_size(r#"{"cols":900,"rows":26}"#).is_none());
    assert!(decode_size(r#"{"cols":1,"rows":0}"#).is_none());
}
