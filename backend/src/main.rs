//! Native ALCOMD backend process. stdout is reserved for length-prefixed protocol frames.
#![forbid(unsafe_code)]

mod application;
mod ipc;
mod protocol;
mod ui;

use application::{Activity, Observation, Project, Settings, activity};
use serde_json::{Value, json};
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

const EXTENSION_ID: &str = "com.vrclearn.alcomd-discord-presence";
const LIMIT: usize = 1024 * 1024;
const POLL: Duration = Duration::from_secs(2);

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "Invalid extension frame")
}

fn read_frame(mut input: impl Read) -> io::Result<Value> {
    let mut header = [0; 4];
    input.read_exact(&mut header)?;
    let size = u32::from_le_bytes(header) as usize;
    if !(1..=LIMIT).contains(&size) {
        return Err(invalid());
    }
    let mut data = vec![0; size];
    input.read_exact(&mut data)?;
    let frame: Value = serde_json::from_slice(&data).map_err(|_| invalid())?;
    if frame["id"].as_str().is_none_or(str::is_empty) {
        return Err(invalid());
    }
    Ok(frame)
}

fn send(frame: Value) -> io::Result<()> {
    let bytes = serde_json::to_vec(&frame)?;
    if bytes.len() > LIMIT {
        return Err(invalid());
    }
    let mut out = io::stdout().lock();
    out.write_all(&(bytes.len() as u32).to_le_bytes())?;
    out.write_all(&bytes)?;
    out.flush()
}

enum Query {
    Sessions,
    Project(u32),
}

struct Pending {
    id: String,
    query: Query,
    started: Instant,
}

struct Backend {
    mode: String,
    directory: PathBuf,
    settings: Settings,
    presence: protocol::Presence,
    pending: Option<Pending>,
    serial: u64,
    preview: Option<Activity>,
    editor_count: Option<u32>,
    next: Instant,
}

impl Backend {
    fn hello(frame: &Value) -> io::Result<Self> {
        let params = &frame["params"];
        let directory = PathBuf::from(params["dataDirectory"].as_str().ok_or_else(invalid)?);
        if frame["method"] != "hello"
            || params["protocol"] != 1
            || params["extensionId"] != EXTENSION_ID
            || params["instanceId"].as_str().is_none_or(str::is_empty)
            || params["packageDigest"].as_str().is_none_or(|s| {
                s.len() != 64
                    || !s
                        .bytes()
                        .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
            })
            || !directory.is_absolute()
        {
            return Err(invalid());
        }
        let mode = params["runMode"]
            .as_str()
            .filter(|mode| matches!(*mode, "on_demand" | "follow_core" | "follow_gui"))
            .ok_or_else(invalid)?;
        Ok(Self {
            mode: mode.into(),
            settings: Settings::load(&directory),
            directory,
            presence: protocol::Presence::default(),
            pending: None,
            serial: 0,
            preview: None,
            editor_count: None,
            next: Instant::now(),
        })
    }

    fn ask(&mut self, query: Query, method: &str, params: Value) -> io::Result<()> {
        self.serial += 1;
        let id = format!("presence_{}", self.serial);
        send(
            json!({"id":id, "method":"core.request", "params":{"method":method, "params":params}}),
        )?;
        self.pending = Some(Pending {
            id,
            query,
            started: Instant::now(),
        });
        Ok(())
    }

    fn tick(&mut self) -> io::Result<()> {
        if self.mode == "on_demand" {
            return Ok(());
        }
        if let Some(pending) = &self.pending {
            if pending.started.elapsed() < POLL * 2 {
                return Ok(());
            }
            self.update(None, None);
            self.pending = None;
        }
        if Instant::now() >= self.next {
            self.next = Instant::now() + POLL;
            self.ask(Query::Sessions, "unity.sessions.current", json!({}))?;
        }
        Ok(())
    }

    fn update(&mut self, count: Option<u32>, project: Option<&Project>) {
        self.editor_count = count;
        self.preview = count.map(|n| activity(&self.settings, project, n));
        self.presence.tick(self.preview.as_ref());
    }

    fn response(&mut self, frame: Value) -> io::Result<()> {
        let Some(pending) = self.pending.take_if(|p| frame["id"] == p.id) else {
            return Ok(());
        };
        match pending.query {
            Query::Sessions => {
                if let Ok(observation) =
                    serde_json::from_value::<Observation>(frame["result"].clone())
                    && let Some(session) = observation.current_session
                {
                    let count = observation.editor_count;
                    if self.settings.needs_project() {
                        self.ask(
                            Query::Project(count),
                            "projects.get",
                            json!({"projectId":session.project_id}),
                        )?;
                    } else {
                        self.update(Some(count), None);
                    }
                } else {
                    self.update(None, None);
                }
            }
            Query::Project(count) => {
                let project =
                    serde_json::from_value::<Project>(frame["result"]["project"].clone()).ok();
                self.update(Some(count), project.as_ref());
            }
        }
        Ok(())
    }

    fn page(&mut self, method: &str, params: &Value) -> Result<Value, &'static str> {
        if params["extensionId"] != EXTENSION_ID
            || params["pageId"] != "presence"
            || params["sessionId"].as_str().is_none_or(str::is_empty)
        {
            return Err("invalid_page");
        }
        let saved = match method {
            "pages.open" | "pages.refresh" => false,
            "pages.close" => return Ok(json!({})),
            "pages.dispatch" if params["action"] == "save" => {
                let settings = serde_json::from_value::<Settings>(params["values"].clone())
                    .ok()
                    .and_then(Settings::checked)
                    .ok_or("invalid_settings")?;
                settings
                    .save(&self.directory)
                    .map_err(|_| "settings_write_failed")?;
                self.settings = settings;
                self.pending = None;
                self.next = Instant::now();
                true
            }
            _ => return Err("unknown_action"),
        };
        Ok(self.document(params, saved))
    }

    fn document(&self, params: &Value, saved: bool) -> Value {
        ui::document(
            params["locale"].as_str().unwrap_or("en-US"),
            &self.settings,
            &self.mode,
            self.presence.status(),
            self.preview.as_ref(),
            saved,
        )
    }
}

fn run() -> io::Result<()> {
    let hello = read_frame(io::stdin().lock())?;
    let mut backend = Backend::hello(&hello)?;
    send(json!({"id":hello["id"],"result":hello["params"]}))?;
    let (sender, queue) = mpsc::sync_channel(8);
    let _reader = std::thread::spawn(move || {
        let mut input = io::stdin().lock();
        while let Ok(frame) = read_frame(&mut input) {
            if sender.send(frame).is_err() {
                break;
            }
        }
    });
    // Keep accepting replies and shutdown while Core commits a new lifetime.
    let mut change: Option<(String, String, Value)> = None;
    let shutdown = loop {
        if change.is_none() {
            backend.tick()?;
        }
        let frame = match queue.recv_timeout(Duration::from_millis(100)) {
            Ok(frame) => frame,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => break None,
        };
        let mut frame = frame;
        if let Some((_, mode, request)) =
            change.take_if(|(id, _, _)| frame["method"].is_null() && frame["id"] == *id)
        {
            if frame["result"]["mode"] != mode {
                send(
                    json!({"id":request["id"],"error":{"code":"settings_write_failed","message":"Could not change runtime mode"}}),
                )?;
                continue;
            }
            backend.mode = mode;
            backend.pending = None;
            if backend.mode == "on_demand" {
                backend.preview = None;
                backend.editor_count = None;
                backend.presence.clear_and_close();
            }
            let result = backend.document(&request["params"], true);
            send(json!({"id":request["id"],"result":result}))?;
            continue;
        }
        let Some(method) = frame["method"].as_str() else {
            backend.response(frame)?;
            continue;
        };
        if method == "shutdown" {
            break Some(frame["id"].clone());
        }
        let method = method.to_owned();
        let mut mode = None;
        if method == "pages.dispatch" && frame["params"]["action"] == "save" {
            if change.is_some() {
                send(
                    json!({"id":frame["id"],"error":{"code":"busy","message":"Save already in progress"}}),
                )?;
                continue;
            }
            let values = frame["params"]["values"]
                .as_object_mut()
                .ok_or_else(invalid)?;
            match (values.remove("show"), values.remove("guiOnly")) {
                (Some(Value::Bool(show)), Some(Value::Bool(gui))) => {
                    mode = Some(if !show {
                        "on_demand"
                    } else if gui {
                        "follow_gui"
                    } else {
                        "follow_core"
                    });
                }
                _ => {
                    send(
                        json!({"id":frame["id"],"error":{"code":"invalid_input","message":"Missing presence settings"}}),
                    )?;
                    continue;
                }
            }
        }
        let response = match backend.page(&method, &frame["params"]) {
            Ok(_) if mode.is_some_and(|value| value != backend.mode) => {
                let mode = mode.ok_or_else(invalid)?;
                backend.serial += 1;
                let id = format!("mode_{}", backend.serial);
                send(json!({"id":id,"method":"lifecycle.setMode","params":{"mode":mode}}))?;
                change = Some((id, mode.to_owned(), frame));
                continue;
            }
            Ok(result) => json!({"id":frame["id"], "result":result}),
            Err(code) => {
                json!({"id":frame["id"], "error":{"code":code, "message":"Page operation failed"}})
            }
        };
        send(response)?;
    };
    let cleared = backend.presence.clear_and_close();
    if let Some(id) = shutdown {
        if cleared {
            send(json!({"id":id, "result":{}}))?;
        } else {
            send(
                json!({"id":id,"error":{"code":"clear_failed","message":"Discord did not confirm activity removal"}}),
            )?;
        }
    }
    Ok(())
}

fn main() -> std::process::ExitCode {
    if run().is_ok() {
        std::process::ExitCode::SUCCESS
    } else {
        std::process::ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_partial_and_oversized_protocol_frames() {
        for bytes in [
            vec![0; 4],
            vec![8, 0, 0, 0, 1],
            ((LIMIT + 1) as u32).to_le_bytes().to_vec(),
        ] {
            assert!(read_frame(&bytes[..]).is_err());
        }
    }

    #[test]
    fn isolated_page_settings_round_trip_and_reject_unexpected_fields() {
        let directory = std::env::temp_dir().join(format!(
            "alcomd-discord-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("time")
                .as_nanos()
        ));
        let hello = json!({"method":"hello","params":{"protocol":1,"instanceId":"sample",
            "extensionId":EXTENSION_ID,"packageDigest":"a".repeat(64),"runMode":"on_demand","dataDirectory":directory}});
        let mut backend = Backend::hello(&hello).expect("hello");
        let mut params = json!({"extensionId":EXTENSION_ID,"pageId":"presence","sessionId":"session",
            "locale":"zh-CN","action":"save","values":{"project":true,"version":false,"count":true,"custom":"Custom"}});
        assert!(!backend.settings.project);
        backend.tick().expect("off by default");
        assert!(backend.pending.is_none());
        let page = backend.page("pages.dispatch", &params).expect("save");
        assert_eq!(page["nodes"][3]["text"], "已保存");
        assert!(Backend::hello(&hello).expect("reload").settings.project);
        params["values"]["extra"] = json!(true);
        assert!(backend.page("pages.dispatch", &params).is_err());
        params["values"] = json!({"project":false,"version":true,"count":false,"custom":""});
        backend.page("pages.dispatch", &params).expect("replace");
        assert!(!Settings::load(&directory).project);
        std::fs::remove_file(directory.join("settings.json")).expect("test settings");
        std::fs::remove_dir(directory).expect("test directory");
    }
}
