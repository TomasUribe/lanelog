//! Bluetooth on Linux, macOS and Windows.
use anyhow::{bail, ensure, Context, Result};
use btleplug::api::{Central, CentralState, Manager as _, Peripheral as _, ScanFilter, WriteType};
use btleplug::platform::{Adapter, Manager, Peripheral};
use futures::StreamExt;
use lanelog::{api::Found, proto::{self, Incoming, Outgoing}, talk::Link};
use std::{collections::HashMap, future::Future, time::Duration};
use tokio::{io::{AsyncReadExt, AsyncWriteExt}, sync::mpsc, time::{sleep, timeout, Instant}};
use uuid::{uuid, Uuid};

const MAKER: u16 = 0x067D;
const SERVICE: Uuid = uuid!("00010001-8589-4d81-9803-a7a8ab3b0c06");
const TO_GOGGLES: Uuid = uuid!("00012001-8589-4d81-9803-a7a8ab3b0c06");
const FROM_GOGGLES: Uuid = uuid!("00012000-8589-4d81-9803-a7a8ab3b0c06");

async fn adapter() -> Result<Adapter> {
    let all = Manager::new().await.context("Bluetooth is not available")?.adapters().await?;
    let a = all.into_iter().next().context("this computer has no Bluetooth adapter")?;
    ensure!(a.adapter_state().await? != CentralState::PoweredOff, "Bluetooth is turned off");
    Ok(a)
}

fn serial(makers: &HashMap<u16, Vec<u8>>) -> Option<String> {
    makers.get(&MAKER).map(|b| b.iter().filter(|c| c.is_ascii_graphic()).map(|&c| c as char).collect())
}

async fn find(wait: Duration) -> Result<Vec<(Peripheral, Found)>> {
    let a = adapter().await?;
    a.start_scan(ScanFilter::default()).await?;
    let end = Instant::now() + wait;
    let mut out = vec![];
    while out.is_empty() && Instant::now() < end {
        sleep(Duration::from_millis(500)).await;
        for p in a.peripherals().await? {
            let Some(info) = p.properties().await? else { continue };
            // connected goggles stop announcing themselves. The system also remembers devices that are off:
            // those are neither connected nor have a signal strength
            let here = info.rssi.is_some() || p.is_connected().await.unwrap_or(false);
            let serial = serial(&info.manufacturer_data).or_else(|| info.services.contains(&SERVICE).then(String::new));
            if let (Some(serial), true) = (serial, here) {
                let found = Found { name: info.local_name.unwrap_or_default(), serial, address: info.address.to_string(), signal: info.rssi };
                out.push((p, found));
            }
        }
    }
    let _ = a.stop_scan().await;
    Ok(out)
}

pub async fn scan(wait: Duration) -> Result<Vec<Found>> {
    Ok(find(wait).await?.into_iter().map(|(_, f)| f).collect())
}

/// Linux needs an explicit step to pair. Other systems ask the user by themselves.
async fn linux_paired(address: &str) -> Result<bool> {
    Ok(bluetoothctl(&["info", address]).await?.lines().any(|l| l.trim() == "Paired: yes"))
}

async fn bluetoothctl(args: &[&str]) -> Result<String> {
    let out = tokio::process::Command::new("bluetoothctl").args(args).kill_on_drop(true).output().await
        .context("bluetoothctl is missing: install the bluez package")?;
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Pairs this computer with the goggles. They may forget the phone they were paired with.
/// Both sides show a code: `same` gets it and answers whether the goggles show the same one.
pub async fn pair<F: Future<Output = bool>>(same: impl FnOnce(String) -> F) -> Result<Found> {
    let (_, f) = find(Duration::from_secs(20)).await?.into_iter().next().context(NOT_FOUND)?;
    if cfg!(target_os = "linux") && !linux_paired(&f.address).await? {
        // Linux only remembers a pairing while the adapter is "pairable", so allow it for this moment only
        let was_off = bluetoothctl(&["show"]).await?.lines().any(|l| l.trim() == "Pairable: no");
        if was_off { bluetoothctl(&["pairable", "on"]).await?; }
        let run = timeout(Duration::from_secs(75), linux_pair("bluetoothctl", &f.address, same)).await
            .unwrap_or_else(|_| bail!("pairing took too long. Try again and confirm the code sooner"));
        if was_off { bluetoothctl(&["pairable", "off"]).await?; }
        // a link left open would keep the goggles silent, so nothing could find them
        let _ = bluetoothctl(&["disconnect", &f.address]).await;
        run?;
        ensure!(linux_paired(&f.address).await?, "the pairing was not saved. Try again");
    }
    Ok(f)
}

/// The six digits in "[agent] Confirm passkey 012345 (yes/no):"
fn code(text: &str) -> Option<String> {
    let (_, after) = text.split_once("Confirm passkey ")?;
    let c = after.get(..6)?;
    (c.bytes().all(|b| b.is_ascii_digit()) && after.contains("(yes/no)")).then(|| c.into())
}

async fn linux_pair<F: Future<Output = bool>>(program: &str, address: &str, same: impl FnOnce(String) -> F) -> Result<()> {
    use std::process::Stdio;
    let mut run = tokio::process::Command::new(program).args(["--agent", "DisplayYesNo"])
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true).spawn()
        .context("bluetoothctl is missing: install the bluez package")?;
    let (mut to, mut from) = (run.stdin.take().context("no input")?, run.stdout.take().context("no output")?);
    sleep(Duration::from_millis(700)).await; // it needs a moment to be ready to show codes
    to.write_all(format!("pair {address}\n").as_bytes()).await?;
    let (mut seen, mut buf, mut same) = (vec![], [0; 2048], Some(same));
    loop {
        let n = from.read(&mut buf).await?;
        ensure!(n > 0, "pairing stopped unexpectedly");
        seen.extend_from_slice(&buf[..n]);
        let text = String::from_utf8_lossy(&seen);
        if text.contains("Pairing successful") { return Ok(()) }
        ensure!(!text.contains("Failed to pair") && !text.contains("not available"), "the goggles did not accept pairing. Turn them on, hold them close and try again");
        if let Some(c) = code(&text) {
            if let Some(ask) = same.take() {
                let yes = ask(c).await;
                to.write_all(if yes { b"yes\n" } else { b"no\n" }).await?;
                ensure!(yes, "not paired, because the codes were not confirmed");
            }
        }
    }
}

const NOT_FOUND: &str = "goggles not found. Turn them on, keep them close, and close the FORM app on your phone";

pub struct Bluetooth { device: Peripheral, to: btleplug::api::Characteristic, inbox: mpsc::UnboundedReceiver<Vec<u8>>, begun: Instant }

impl Bluetooth {
    pub async fn connect() -> Result<Self> {
        let (device, f) = find(Duration::from_secs(20)).await?.into_iter().next().context(NOT_FOUND)?;
        if cfg!(target_os = "linux") {
            ensure!(linux_paired(&f.address).await?, "this computer is not paired with the goggles yet");
        }
        let link = timeout(Duration::from_secs(25), Self::open(device.clone())).await
            .unwrap_or_else(|_| bail!("connecting took too long"));
        if link.is_err() {
            let _ = device.disconnect().await;
        }
        link
    }

    async fn open(device: Peripheral) -> Result<Self> {
        device.connect().await?;
        device.discover_services().await?;
        let all = device.characteristics();
        let pick = |id| all.iter().find(|c| c.uuid == id).cloned().context("these goggles speak a different protocol");
        let (to, from) = (pick(TO_GOGGLES)?, pick(FROM_GOGGLES)?);
        let mut notes = device.notifications().await?;
        device.subscribe(&from).await?;
        let (tx, inbox) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Some(n) = notes.next().await {
                if n.uuid == FROM_GOGGLES && tx.send(n.value).is_err() {
                    break;
                }
            }
        });
        Ok(Self { device, to, inbox, begun: Instant::now() })
    }

    pub async fn close(self) {
        let _ = self.device.disconnect().await;
    }
}

impl Link for Bluetooth {
    async fn send(&mut self, m: Outgoing) -> Result<()> {
        self.device.write(&self.to, &m.encode(), WriteType::WithResponse).await.context("the goggles refused a request")
    }
    async fn receive(&mut self, wait: Duration) -> Result<Incoming> {
        let b = timeout(wait, self.inbox.recv()).await.context("the goggles stopped answering")?.context("the goggles disconnected")?;
        proto::decode(&b)
    }
    fn now(&self) -> Duration { self.begun.elapsed() }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[tokio::test]
    async fn pairs_only_when_the_code_is_confirmed() {
        use std::os::unix::fs::PermissionsExt;
        let f = std::env::temp_dir().join(format!("lanelog-fake-bluetoothctl-{}", std::process::id()));
        std::fs::write(&f, "#!/bin/sh\nread a\n[ \"$a\" = 'pair AA' ] || exit 1\nprintf '[agent] Confirm passkey 051'\nsleep 0.1\nprintf '853 (yes/no): '\nread b\n[ $b = yes ] && echo Pairing successful || echo Failed to pair\n").unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o700)).unwrap();
        let p = f.to_str().unwrap();
        linux_pair(p, "AA", |c| async move { c == "051853" }).await.unwrap();
        assert!(linux_pair(p, "AA", |_| async { false }).await.unwrap_err().to_string().contains("not confirmed"));
        assert!(linux_pair(p, "BB", |_| async { true }).await.is_err());
        std::fs::remove_file(&f).unwrap();
    }
}
