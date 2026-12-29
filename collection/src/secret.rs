//! Steps for passwords. The run log keeps every command and every file
//! preview, so these send the secret as the command's stdin, which it does
//! not keep, and show no preview.

use anyhow::{Result, bail};
use dejavu::{HostCommand, JobContext, SshClient, Step, StepOutcome, quote};

/// A file only the given user may read, such as a `.pgpass`.
struct SecretFileStep {
    path: String,
    contents: String,
    owner: String,
    mode: u32,
}

impl Step for SecretFileStep {
    type Output = bool;

    fn summary(&self) -> String {
        format!("secret file {} ({}, {:o})", self.path, self.owner, self.mode)
    }

    async fn apply(&self, client: &SshClient) -> Result<StepOutcome<bool>> {
        let path = quote(&self.path);
        let wanted = quote(&format!("{0}:{0}:{1:o}", self.owner, self.mode));
        let same = format!("cmp -s - {path} && [ \"$(stat -c %U:%G:%a {path})\" = {wanted} ]");
        let input = self.contents.as_bytes();
        if client.exec_with_input(&HostCommand::shell(&same), input).await?.status.success() {
            return Ok(StepOutcome { output: false, changed: false });
        }
        // Made beside the file and moved over it, so it is never seen
        // half-written or with the wrong owner.
        let write = format!(
            "set -e; t=$(mktemp \"$(dirname {path})/.secret.XXXXXX\"); trap 'rm -f \"$t\"' EXIT; \
             cat > \"$t\"; chown {owner}:{owner} \"$t\"; chmod {mode:o} \"$t\"; mv -f \"$t\" {path}; trap - EXIT",
            owner = quote(&self.owner),
            mode = self.mode,
        );
        let output = client.exec_with_input(&HostCommand::shell(&write), input).await?;
        if !output.status.success() {
            bail!("writing {} failed: {}", self.path, String::from_utf8_lossy(&output.stderr).trim());
        }
        Ok(StepOutcome { output: true, changed: true })
    }
}

/// A command that reads a secret from stdin, such as `psql -f -`.
struct SecretInputStep {
    summary: String,
    command: String,
    input: String,
    secret: String,
}

impl Step for SecretInputStep {
    type Output = ();

    fn summary(&self) -> String {
        self.summary.clone()
    }

    async fn apply(&self, client: &SshClient) -> Result<StepOutcome<()>> {
        let output = client
            .exec_with_input(&HostCommand::shell(&self.command), self.input.as_bytes())
            .await?;
        if !output.status.success() {
            // An error may quote its input, such as psql's `LINE 1: ...`.
            let stderr = String::from_utf8_lossy(&output.stderr).replace(&self.secret, "********");
            bail!("{} failed with {}: {}", self.summary, output.status, stderr.trim());
        }
        Ok(StepOutcome { output: (), changed: true })
    }
}

/// Makes `path` hold `contents`, owned by `owner` and its group with `mode`,
/// without the contents showing up in the run's log. Whether it changed.
///
/// # Errors
///
/// If the SSH connection fails or the file cannot be written.
pub async fn secret_file<THost, TTag>(
    ctx: &mut JobContext<'_, THost, TTag>,
    path: &str,
    contents: String,
    owner: &str,
    mode: u32,
) -> Result<bool> {
    ctx.step(SecretFileStep {
        path: path.to_owned(),
        contents,
        owner: owner.to_owned(),
        mode,
    })
    .await
}

/// Runs `command` with `input` as its stdin. The log shows `summary` and
/// `command`, never `input`; `secret` is blanked out of any error.
///
/// # Errors
///
/// If the SSH connection fails or the command fails.
pub async fn secret_input<THost, TTag>(
    ctx: &mut JobContext<'_, THost, TTag>,
    summary: &str,
    command: &str,
    input: String,
    secret: &str,
) -> Result<()> {
    ctx.step(SecretInputStep {
        summary: summary.to_owned(),
        command: command.to_owned(),
        input,
        secret: secret.to_owned(),
    })
    .await
}
