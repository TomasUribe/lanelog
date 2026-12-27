use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use std::{path::PathBuf, time::Duration};

use lanelog::{api::{App, Task}, store::{self, Disk, Report, Store}};
use std::path::Path;

mod bluetooth;
mod web;

/// The library as ordinary files in a folder.
struct Folder(PathBuf);
impl Folder {
    fn path(&self, kind: &str, name: &str) -> PathBuf { self.0.join(kind).join(if kind == "files" { format!("{name}.fit") } else { name.into() }) }
}
impl Disk for Folder {
    fn get(&self, kind: &str, name: &str) -> Result<Option<Vec<u8>>> {
        match std::fs::read(self.path(kind, name)) {
            Ok(b) => Ok(Some(b)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e).with_context(|| format!("cannot read {kind}/{name}")),
        }
    }
    fn put(&self, kind: &str, name: &str, data: &[u8]) -> Result<()> {
        let path = self.path(kind, name);
        std::fs::create_dir_all(self.0.join(kind)).with_context(|| format!("cannot create {}", self.0.display()))?;
        // write beside the target, then swap, so a full disk never leaves half a file
        let tmp = path.with_extension("tmp");
        let done = std::fs::write(&tmp, data).and_then(|()| std::fs::rename(&tmp, &path));
        if done.is_err() { let _ = std::fs::remove_file(&tmp); }
        done.with_context(|| format!("cannot save {}", path.display()))
    }
    fn delete(&self, kind: &str, name: &str) -> Result<()> { Ok(std::fs::remove_file(self.path(kind, name))?) }
    fn list(&self, kind: &str) -> Result<Vec<String>> {
        let Ok(dir) = std::fs::read_dir(self.0.join(kind)) else { return Ok(vec![]) };
        let names = dir.map(|e| Ok(e?.file_name().to_string_lossy().into_owned())).collect::<std::io::Result<Vec<_>>>()?;
        Ok(names.into_iter().filter(|n| !n.ends_with(".tmp")).map(|n| n.strip_suffix(".fit").map(Into::into).unwrap_or(n)).collect())
    }
}

pub fn open(dir: &Path) -> Result<Store> { Store::new(Box::new(Folder(dir.into()))) }

fn import(s: &mut Store, path: &Path) -> Result<Report> {
    if !path.is_dir() {
        return s.import(&path.file_name().unwrap_or_default().to_string_lossy(), &std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))?);
    }
    let mut sum = Report::default();
    let mut entries: Vec<PathBuf> = std::fs::read_dir(path)?.map(|e| Ok(e?.path())).collect::<std::io::Result<_>>()?;
    entries.sort();
    for p in entries.into_iter().filter(|p| p.is_dir() || p.extension().is_some_and(|x| x.eq_ignore_ascii_case("fit") || x.eq_ignore_ascii_case("zip"))) {
        let r = import(s, &p)?;
        sum.new += r.new;
        sum.known += r.known;
        sum.skipped.extend(r.skipped);
    }
    Ok(sum)
}

/// A free, offline swim log that can copy your own swims from FORM swim goggles.
/// Not made or endorsed by FORM.
#[derive(Parser)]
#[command(version)]
struct Args {
    /// Folder for your swims
    #[arg(long, global = true, env = "LANELOG_DATA")]
    data: Option<PathBuf>,
    #[command(subcommand)]
    run: Option<Run>,
}

#[derive(Subcommand)]
enum Run {
    /// Open the app in your browser (default)
    Serve { #[arg(long, default_value_t = 7878)] port: u16, #[arg(long)] no_browser: bool },
    /// Add .fit files, a FORM export .zip, or folders
    Import { paths: Vec<PathBuf> },
    /// Look for goggles nearby
    Scan,
    /// Pair this computer with the goggles. Your phone may have to be paired again afterwards
    Pair,
    /// Test the connection without needing a swim. Only reads: settings, and a longer list that arrives in pieces
    Check,
    /// Put your own screens on the goggles, as designed in the app. Replaces the screens already there
    Screens,
    /// Save your goggles key from a Bluetooth recording of your phone syncing
    Key { recording: PathBuf },
    /// Save everything in one zip, for example to move to your phone
    Backup { file: PathBuf },
    /// Copy swims from the goggles
    Sync {
        /// Tell the goggles the swims arrived. They may then delete them, and the FORM app will not get them
        #[arg(long)] confirm: bool,
        /// Also copy raw sensor files, if there are any
        #[arg(long)] sensor: bool,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();
    let dir = match args.data { Some(d) => d, None => dirs::data_dir().context("no folder for app data; use --data")?.join("lanelog") };
    let open = || open(&dir);
    match args.run.unwrap_or(Run::Serve { port: 7878, no_browser: false }) {
        Run::Serve { port, no_browser } => {
            let app = web::router(App::new(open()?, "desktop"));
            let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await.with_context(|| format!("port {port} is taken. Is LaneLog already open? Try --port 7879"))?;
            let url = format!("http://localhost:{port}");
            println!("LaneLog is running at {url}\nYour swims are in {}\nPress Ctrl+C to stop.", dir.display());
            if !no_browser {
                let (cmd, first): (_, &[&str]) = if cfg!(windows) { ("cmd", &["/C", "start"]) } else if cfg!(target_os = "macos") { ("open", &[]) } else { ("xdg-open", &[]) };
                let _ = std::process::Command::new(cmd).args(first).arg(&url).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn();
            }
            axum::serve(listener, app).with_graceful_shutdown(async { let _ = tokio::signal::ctrl_c().await; }).await?;
        }
        Run::Import { paths } => {
            let mut s = open()?;
            for p in paths {
                let r = import(&mut s, &p)?;
                println!("{}: {} new, {} already known, {} skipped", p.display(), r.new, r.known, r.skipped.len());
                for x in r.skipped { println!("  skipped {x}") }
            }
        }
        Run::Scan => {
            let found = bluetooth::scan(Duration::from_secs(20)).await?;
            for f in &found { println!("{}  serial {}  {} dBm", f.name, f.serial, f.signal.unwrap_or(0)) }
            if found.is_empty() { println!("No goggles found. Turn them on and keep them close.") }
        }
        Run::Pair => println!("Paired with {}", bluetooth::pair(|code| async move {
            println!("Do the goggles show {code}? Type yes only if it is the same:");
            // a plain thread, so that waiting for an answer never blocks closing the program
            let (tx, rx) = tokio::sync::oneshot::channel();
            std::thread::spawn(move || { let mut s = String::new(); let _ = std::io::stdin().read_line(&mut s); let _ = tx.send(s.trim().eq_ignore_ascii_case("yes")); });
            rx.await.unwrap_or(false)
        }).await?.name),
        Run::Screens => println!("{}", web::goggles(&App::new(open()?, "desktop"), Task::Screens).await?),
        Run::Check => println!("{}", web::goggles(&App::new(open()?, "desktop"), Task::Check).await?),
        Run::Key { recording } => {
            open()?.set_key(&store::find_key(&std::fs::read(recording)?)?)?;
            println!("Key saved");
        }
        Run::Sync { confirm, sensor } => println!("{}", web::goggles(&App::new(open()?, "desktop"), Task::Sync { confirm, sensor }).await?),
        Run::Backup { file } => { std::fs::write(&file, open()?.backup()?)?; println!("Saved {}. It holds your swims and goggles key: keep it private", file.display()) }
    }
    Ok(())
}
