use std::{
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use russh_sftp::{
    client::SftpSession,
    protocol::{FileAttributes, OpenFlags},
};
use tokio::io::{self, AsyncReadExt, AsyncWriteExt};

use crate::ssh::{Session, quote, unique_file_name};

pub struct Unit {
    pub name: String,
    pub state: String,
    pub description: String,
}

pub async fn services(session: &Session) -> Result<Vec<Unit>> {
    list_services(session, "--all").await
}

async fn list_services(session: &Session, state: &str) -> Result<Vec<Unit>> {
    let output = session.exec(&format!(
        "LC_ALL=C systemctl list-units --type=service {state} --plain --no-legend --no-pager --full",
    )).await?;
    Ok(output
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let name = words.next()?;
            let _load = words.next()?;
            let _active = words.next()?;
            let state = words.next()?;
            Some(Unit {
                name: name.into(),
                state: state.into(),
                description: words.collect::<Vec<_>>().join(" "),
            })
        })
        .collect())
}

pub struct ServiceSummary {
    pub running: usize,
    pub failed: Vec<String>,
}

pub struct JournalEntry {
    pub time: Option<i64>,
    pub source: String,
    pub text: String,
    pub priority: Option<u8>,
}

pub struct OverviewDetails {
    pub services: Result<ServiceSummary>,
    pub docker: Result<usize>,
    pub journal: Result<Vec<JournalEntry>>,
}

pub async fn overview_details(session: &Session) -> OverviewDetails {
    let (services, docker, journal) = tokio::join!(
        list_services(session, "--state=running,failed"),
        session.exec("docker ps --filter status=running --format '{{.ID}}'"),
        session.exec("journalctl --no-pager --quiet -n 6 -o json --output-fields=MESSAGE,PRIORITY,_SYSTEMD_UNIT,SYSLOG_IDENTIFIER"),
    );
    OverviewDetails {
        services: services.map(|units| ServiceSummary {
            running: units.iter().filter(|unit| unit.state == "running").count(),
            failed: units
                .into_iter()
                .filter(|unit| unit.state == "failed")
                .map(|unit| unit.name)
                .collect(),
        }),
        docker: docker.map(|output| {
            output
                .lines()
                .filter(|line| !line.trim().is_empty())
                .count()
        }),
        journal: journal.map(|output| {
            output
                .lines()
                .rev()
                .filter_map(|line| {
                    let json: serde_json::Value = serde_json::from_str(line).ok()?;
                    Some(JournalEntry {
                        time: json["__REALTIME_TIMESTAMP"]
                            .as_str()
                            .and_then(|value| value.parse::<i64>().ok())
                            .map(|micros| micros / 1_000_000),
                        source: json["SYSLOG_IDENTIFIER"]
                            .as_str()
                            .or_else(|| json["_SYSTEMD_UNIT"].as_str())
                            .unwrap_or("journal")
                            .chars()
                            .take(60)
                            .collect(),
                        text: json["MESSAGE"]
                            .as_str()?
                            .split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" ")
                            .chars()
                            .take(300)
                            .collect(),
                        priority: json["PRIORITY"]
                            .as_str()
                            .and_then(|value| value.parse().ok()),
                    })
                })
                .collect()
        }),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Docker {
    Containers,
    Images,
    Volumes,
    Compose,
}

impl Docker {
    pub const ALL: [Self; 4] = [Self::Containers, Self::Images, Self::Volumes, Self::Compose];

    pub fn label(self) -> &'static str {
        match self {
            Self::Containers => "Containers",
            Self::Images => "Images",
            Self::Volumes => "Volumes",
            Self::Compose => "Compose",
        }
    }
}

pub struct DockerItem {
    pub id: String,
    pub name: String,
    pub detail: String,
    pub config: String,
}

pub async fn docker(session: &Session, kind: Docker) -> Result<Vec<DockerItem>> {
    if kind == Docker::Compose {
        let output = session
            .exec("docker compose ls --all --format json")
            .await?;
        let rows: Vec<serde_json::Value> =
            serde_json::from_str(&output).context("Could not read Compose projects")?;
        return Ok(rows
            .into_iter()
            .filter_map(|row| {
                let name = row.get("Name")?.as_str()?.to_owned();
                Some(DockerItem {
                    id: name.clone(),
                    name,
                    detail: row["Status"].as_str().unwrap_or_default().into(),
                    config: row["ConfigFiles"].as_str().unwrap_or_default().into(),
                })
            })
            .collect());
    }
    let (base, format) = match kind {
        Docker::Containers => (
            "docker ps -a --no-trunc",
            "{{.ID}}\t{{.Names}}\t{{.Status}}",
        ),
        Docker::Images => (
            "docker image ls --no-trunc",
            "{{.ID}}\t{{.Repository}}:{{.Tag}}\t{{.Size}}",
        ),
        Docker::Volumes => ("docker volume ls", "{{.Name}}\t{{.Name}}\t{{.Driver}}"),
        Docker::Compose => unreachable!(),
    };
    let output = session
        .exec(&format!("{base} --format {}", quote(format)))
        .await?;
    Ok(output
        .lines()
        .filter_map(|line| {
            let mut fields = line.splitn(3, '\t');
            Some(DockerItem {
                id: fields.next()?.into(),
                name: fields.next()?.into(),
                detail: fields.next()?.into(),
                config: String::new(),
            })
        })
        .collect())
}

pub fn compose_command(item: &DockerItem, action: &str) -> Option<String> {
    if item.config.is_empty() || !item.config.split(',').all(|file| file.starts_with('/')) {
        return None;
    }
    let flags = item
        .config
        .split(',')
        .map(|file| format!("-f {}", quote(file)))
        .collect::<Vec<_>>()
        .join(" ");
    Some(format!(
        "docker compose -p {} {flags} {action}",
        quote(&item.id)
    ))
}

pub struct Entry {
    pub name: String,
    pub directory: bool,
    pub regular: bool,
    pub size: u64,
}

pub struct Listing {
    pub path: String,
    pub entries: Vec<Entry>,
}

pub async fn list(sftp: &SftpSession, path: String) -> Result<Listing> {
    let path = sftp.canonicalize(path).await?;
    let mut entries = Vec::new();
    for entry in sftp.read_dir(path.clone()).await? {
        let name = entry.file_name();
        if name == "." || name == ".." || name.contains('/') || name.contains('�') {
            continue;
        }
        let metadata = entry.metadata();
        entries.push(Entry {
            name,
            directory: metadata.is_dir(),
            regular: metadata.is_regular(),
            size: metadata.len(),
        });
    }
    entries.sort_unstable_by(|a, b| {
        b.directory
            .cmp(&a.directory)
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(Listing { path, entries })
}

const EDIT_LIMIT: u64 = 1024 * 1024;

#[derive(Clone)]
pub struct RemoteText {
    pub path: String,
    pub text: String,
    metadata: FileAttributes,
}

pub async fn read_text(sftp: &SftpSession, path: String) -> Result<RemoteText> {
    let metadata = sftp.symlink_metadata(path.clone()).await?;
    ensure!(metadata.is_regular(), "The editor requires a regular file");
    let mut data = Vec::new();
    sftp.open(path.clone())
        .await?
        .take(EDIT_LIMIT + 1)
        .read_to_end(&mut data)
        .await?;
    ensure!(
        data.len() as u64 <= EDIT_LIMIT,
        "The editor supports files up to 1 MiB"
    );
    ensure!(!data.contains(&0), "The editor requires a UTF-8 text file");
    Ok(RemoteText {
        path,
        text: String::from_utf8(data).context("The editor requires a UTF-8 text file")?,
        metadata,
    })
}

pub async fn save_text(
    sftp: &SftpSession,
    original: RemoteText,
    text: String,
) -> Result<RemoteText> {
    ensure!(
        text.len() as u64 <= EDIT_LIMIT,
        "The editor supports files up to 1 MiB"
    );
    let current = read_text(sftp, original.path.clone()).await?;
    ensure!(
        current.text == original.text
            && current.metadata.mtime == original.metadata.mtime
            && current.metadata.permissions == original.metadata.permissions
            && current.metadata.uid == original.metadata.uid
            && current.metadata.gid == original.metadata.gid,
        "The file changed on the server. Reopen it before saving."
    );
    let (directory, _) = original
        .path
        .rsplit_once('/')
        .context("A full file path is required")?;
    let temporary = format!("{directory}/{}", unique_file_name());
    let mut attributes = FileAttributes::empty();
    attributes.permissions = Some(0o600);
    let mut file = sftp
        .open_with_flags_and_attributes(
            temporary.clone(),
            OpenFlags::CREATE | OpenFlags::EXCLUDE | OpenFlags::WRITE,
            attributes,
        )
        .await?;
    let result = async {
        file.write_all(text.as_bytes()).await?;
        file.shutdown().await?;
        let mut attributes = FileAttributes::empty();
        attributes.permissions = current.metadata.permissions;
        attributes.uid = current.metadata.uid;
        attributes.gid = current.metadata.gid;
        sftp.set_metadata(temporary.clone(), attributes).await?;
        ensure!(
            sftp.posix_rename(temporary.clone(), original.path.clone())
                .await?,
            "This server does not support atomic SFTP replacement"
        );
        read_text(sftp, original.path).await
    }
    .await;
    if result.is_err() {
        let _ = sftp.remove_file(temporary).await;
    }
    result
}

pub async fn upload(sftp: &SftpSession, path: PathBuf, directory: String) -> Result<()> {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .context("The local filename must be UTF-8")?;
    ensure!(
        tokio::fs::metadata(&path).await?.is_file(),
        "Select a regular local file"
    );
    let mut local = tokio::fs::File::open(&path).await?;
    let target = format!("{}/{name}", directory.trim_end_matches('/'));
    let mut attributes = FileAttributes::empty();
    attributes.permissions = Some(0o600);
    let temporary = format!("{}/{}", directory.trim_end_matches('/'), unique_file_name());
    let mut remote = sftp
        .open_with_flags_and_attributes(
            temporary.clone(),
            OpenFlags::CREATE | OpenFlags::EXCLUDE | OpenFlags::WRITE,
            attributes,
        )
        .await?;
    let result = async {
        io::copy(&mut local, &mut remote).await?;
        remote.shutdown().await?;
        sftp.rename(temporary.clone(), target)
            .await
            .context("Could not publish uploaded file")?;
        Ok(())
    }
    .await;
    if result.is_err() {
        let _ = sftp.remove_file(temporary).await;
    }
    result
}

pub async fn download(sftp: &SftpSession, source: String, path: PathBuf) -> Result<()> {
    let parent = path
        .parent()
        .context("Enter the complete local destination path")?;
    let temporary = parent.join(unique_file_name());
    ensure!(
        sftp.symlink_metadata(source.clone()).await?.is_regular(),
        "The download requires a regular file"
    );
    let mut remote = sftp.open(source).await?;
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temporary)?;
    let mut local = tokio::fs::File::from_std(file);
    let result: Result<()> = async {
        io::copy(&mut remote, &mut local).await?;
        local.sync_all().await?;
        tokio::fs::hard_link(&temporary, &path).await.context(
            "Could not publish downloaded file. The destination must not already exist.",
        )?;
        Ok(())
    }
    .await;
    let _ = tokio::fs::remove_file(temporary).await;
    result
}

pub fn parent(path: &str) -> String {
    Path::new(path)
        .parent()
        .and_then(Path::to_str)
        .unwrap_or("/")
        .to_owned()
}
