//! Launch the production API on a disposable loopback port.
use deslopify_me::api::{Client, RunResult, RunStatus, StartRun};
use std::{
    io::{BufRead, BufReader},
    path::Path,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

pub const TOKEN: &str = "integration-test-api-token-not-a-real-secret";

pub struct EditingApi {
    pub client: Client,
    process: Child,
}

impl EditingApi {
    pub fn start(directory: &Path, configure: impl FnOnce(&mut Command)) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_deslop-api"));
        command
            .current_dir(directory)
            .env_clear()
            .env("DESLOP_API_PORT", "0")
            .env("DESLOP_API_TOKEN", TOKEN)
            .env("HOME", directory)
            .env("OPENROUTER_API_KEY", "fixture-only")
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        configure(&mut command);
        let mut process = command.spawn().unwrap();
        let mut line = String::new();
        BufReader::new(process.stderr.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let address = line
            .trim()
            .strip_prefix("Deslop API listening on ")
            .unwrap_or_else(|| {
                let _ = process.kill();
                let _ = process.wait();
                panic!("API failed to start: {line}");
            })
            .to_owned();
        let client = Client::new(&address, TOKEN).unwrap();
        Self { client, process }
    }

    pub fn run(&self, input: &StartRun) -> (RunStatus, RunResult) {
        let created = self.client.start(input).unwrap();
        let limit = Instant::now() + Duration::from_secs(15);
        loop {
            let status = self.client.status(&created.id).unwrap();
            if !status.running {
                return (status, self.client.result(&created.id).unwrap());
            }
            assert!(
                Instant::now() < limit,
                "run timed out: {}",
                status.snapshot.phase
            );
            thread::sleep(Duration::from_millis(30));
        }
    }
}

impl Drop for EditingApi {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}
