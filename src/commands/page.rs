//! Starts and closes the comparison page.

use super::{data_folder, sessions};
use groceries::{
    carts,
    db::Db,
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
fn site_file() -> Result<PathBuf> {
    Ok(data_folder()?.join("site"))
}

pub fn serve(db: &Db) -> Result<()> {
    let mut random = [0u8; 16];
    File::open("/dev/urandom")?.read_exact(&mut random)?;
    let secret: String = random.iter().map(|b| format!("{b:02x}")).collect();
    let site = Site::new(secret.clone())?;
    let path = site_file()?;
    let _ = fs::remove_file(&path);
    let mut file = File::options()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)?;
    writeln!(file, "{} {secret}", site.port())?;
    drop(file);
    let sessions = sessions()?;
    let result = site.run(
        db,
        &Actions {
            approved: &start_fill,
            link: &|store| carts::link(&sessions, store),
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
fn running_site() -> Result<Option<(u16, String)>> {
    let Ok(text) = fs::read_to_string(site_file()?) else {
        return Ok(None);
    };
    let Some((port, secret)) = text.trim().split_once(' ') else {
        return Ok(None);
    };
    let Ok(port) = port.parse() else {
        return Ok(None);
    };
    Ok(TcpStream::connect(("127.0.0.1", port))
        .is_ok()
        .then(|| (port, secret.to_string())))
}

pub fn open_site() -> Result<()> {
    if running_site()?.is_none() {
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
        if let Some((port, _)) = running_site()? {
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

pub fn close_site() -> Result<bool> {
    let Some((port, secret)) = running_site()? else {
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
