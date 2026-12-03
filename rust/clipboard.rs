use std::{io, process::Stdio, time::Duration};

use tokio::{io::AsyncWriteExt, process::Command, runtime, time};

const TIMEOUT: Duration = Duration::from_secs(5);

fn command(args: &[&str]) -> Command {
    let mut command = Command::new(args[0]);
    command.args(&args[1..]).kill_on_drop(true);
    command
}

async fn write_with(args: &[&str], text: &str) -> io::Result<bool> {
    let mut child = command(args).stdin(Stdio::piped()).spawn()?;
    let mut stdin = child.stdin.take().expect("clipboard stdin was piped");
    // Copy tools inherit the terminal descriptors. A backend may fork a
    // long-lived clipboard owner, which must not keep a pipe reader open here.
    match stdin.write_all(text.as_bytes()).await {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => {}
        Err(error) => return Err(error),
    }
    drop(stdin);
    Ok(child.wait().await?.success())
}

pub fn write(text: &str) -> bool {
    let Ok(runtime) = runtime::Builder::new_current_thread().enable_all().build() else {
        return false;
    };
    let commands: &[&[&str]] = &[
        &["pbcopy"],
        &["wl-copy"],
        &["xclip", "-selection", "clipboard"],
        &["xsel", "-ib"],
    ];
    runtime.block_on(async {
        for args in commands {
            if matches!(
                time::timeout(TIMEOUT, write_with(args, text)).await,
                Ok(Ok(true))
            ) {
                return true;
            }
        }
        false
    })
}

pub fn read() -> Option<String> {
    let runtime = runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok()?;
    let commands: &[&[&str]] = &[
        &["pbpaste"],
        &["wl-paste", "-n"],
        &["xclip", "-selection", "clipboard", "-o"],
        &["xsel", "-ob"],
    ];
    runtime.block_on(async {
        for args in commands {
            let output = time::timeout(TIMEOUT, command(args).stdin(Stdio::null()).output()).await;
            if let Ok(Ok(output)) = output
                && output.status.success()
                && let Ok(text) = String::from_utf8(output.stdout)
            {
                return Some(text.replace("\r\n", "\n").replace('\r', "\n"));
            }
        }
        None
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[tokio::test]
    async fn copy_returns_while_background_clipboard_owner_is_alive() {
        let folder =
            std::env::temp_dir().join(format!("deslop-clipboard-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&folder).unwrap();
        let receipt = folder.join("receipt");
        let release = folder.join("release");
        let departed = folder.join("departed");
        let args = [
            "/bin/sh",
            "-c",
            concat!(
                "cat > \"$1\"; ",
                "(n=0; while [ ! -e \"$2\" ] && [ \"$n\" -lt 60 ]; do ",
                "sleep 0.1; n=$((n+1)); done; touch \"$3\") &",
            ),
            "fixture-copy",
            receipt.to_str().unwrap(),
            release.to_str().unwrap(),
            departed.to_str().unwrap(),
        ];
        let copy = time::timeout(Duration::from_secs(3), write_with(&args, "draft\n")).await;
        let pending = !departed.exists();
        fs::write(&release, "").unwrap();
        for _ in 0..40 {
            if departed.exists() {
                break;
            }
            time::sleep(Duration::from_millis(25)).await;
        }
        let copied = fs::read(&receipt).unwrap();
        fs::remove_dir_all(folder).unwrap();
        assert!(matches!(copy, Ok(Ok(true))));
        assert!(pending, "copy waited for the background clipboard owner");
        assert_eq!(copied, b"draft\n");
    }
}
