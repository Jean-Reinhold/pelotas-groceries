//! Starts and closes the comparison page.

use super::Tool;
use groceries::{
    carts,
    error::{Error, Result},
    site::{Actions, Site},
};
use std::{
    env,
    fs::{self, File},
    io::{Read, Write},
    net::TcpStream,
    os::unix::{fs::OpenOptionsExt, process::CommandExt},
    path::PathBuf,
    process::{self, Stdio},
    thread,
    time::Duration,
};

/// The file with the port and the secret of the running site.
fn site_file(tool: &Tool) -> PathBuf {
    tool.folder.join("site")
}

pub fn serve(tool: &Tool) -> Result<()> {
    let mut random = [0u8; 16];
    File::open("/dev/urandom")?.read_exact(&mut random)?;
    let secret: String = random.iter().map(|b| format!("{b:02x}")).collect();
    let site = Site::new(secret.clone())?;
    let path = site_file(tool);
    let _ = fs::remove_file(&path);
    let mut file = File::options()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)?;
    writeln!(file, "{} {secret}", site.port())?;
    drop(file);
    let result = site.run(
        &tool.db,
        &Actions {
            approved: &start_fill,
            link: &|store| carts::link(&tool.sessions, store),
        },
    );
    let _ = fs::remove_file(&path);
    result
}

/// Fills the carts of the approved plan in the background. The page shows how far it is.
fn start_fill() -> Result<()> {
    let mut job = process::Command::new(env::current_exe()?)
        .arg("fill")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()?;
    thread::spawn(move || job.wait());
    Ok(())
}

/// The port and the secret of a site that answers.
fn running_site(tool: &Tool) -> Option<(u16, String)> {
    let text = fs::read_to_string(site_file(tool)).ok()?;
    let (port, secret) = text.trim().split_once(' ')?;
    let port = port.parse().ok()?;
    TcpStream::connect(("127.0.0.1", port)).ok()?;
    Some((port, secret.to_string()))
}

pub fn open_site(tool: &Tool) -> Result<()> {
    if running_site(tool).is_none() {
        process::Command::new(env::current_exe()?)
            .arg("serve")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            // The site goes on when the terminal of the agent closes.
            .process_group(0)
            .spawn()?;
    }
    for _ in 0..50 {
        if let Some((port, _)) = running_site(tool) {
            let url = format!("http://127.0.0.1:{port}/");
            println!("{url}");
            let opened = ["open", "xdg-open"].iter().any(|opener| {
                process::Command::new(opener)
                    .arg(&url)
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .is_ok_and(|s| s.success())
            });
            if !opened {
                eprintln!("groceries: could not open a browser. Open the address above");
            }
            return Ok(());
        }
        thread::sleep(Duration::from_millis(100));
    }
    Err(Error::data("the site did not start"))
}

pub fn close_site(tool: &Tool) -> Result<bool> {
    let Some((port, secret)) = running_site(tool) else {
        return Ok(false);
    };
    let mut stream = TcpStream::connect(("127.0.0.1", port))?;
    write!(
        stream,
        "POST /close HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{secret}",
        secret.len()
    )?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer)?;
    Ok(answer.starts_with("HTTP/1.1 200"))
}
