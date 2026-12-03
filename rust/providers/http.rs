//! HTTP settings and streaming response decoding shared by the editor clients.

use super::ProviderError;
use async_compression::tokio::bufread::{DeflateDecoder, GzipDecoder, ZlibDecoder, ZstdDecoder};
use futures_util::TryStreamExt;
use reqwest::header::{ACCEPT_ENCODING, CONNECTION, CONTENT_ENCODING, HeaderMap, HeaderValue};
use std::fs;
use std::io::{self, Cursor};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::time::Duration;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio_util::io::StreamReader;

pub(super) fn client_builder(
    timeout: Duration,
    idle_connections: usize,
) -> Result<reqwest::ClientBuilder, ProviderError> {
    let mut headers = HeaderMap::new();
    headers.insert(
        ACCEPT_ENCODING,
        HeaderValue::from_static("gzip, deflate, zstd"),
    );
    headers.insert(CONNECTION, HeaderValue::from_static("keep-alive"));
    let mut builder = reqwest::Client::builder()
        .default_headers(headers)
        .http1_only()
        .http1_title_case_headers()
        .pool_idle_timeout(Duration::from_secs(5))
        .pool_max_idle_per_host(idle_connections)
        .connect_timeout(timeout)
        .read_timeout(timeout)
        .retry(reqwest::retry::never())
        // Decoding here handles chained casings and raw deflate even if another
        // crate enables reqwest's automatic single-encoding decompressors.
        .no_gzip()
        .no_brotli()
        .no_deflate()
        .no_zstd();
    if let Some(roots) = custom_roots(false)? {
        builder = builder.tls_built_in_root_certs(false);
        for root in roots {
            builder = builder.add_root_certificate(root);
        }
    }
    Ok(builder)
}

/// HTTPX2 replaces the system trust roots with one explicit path, choosing
/// SSL_CERT_FILE before SSL_CERT_DIR. urllib instead uses OpenSSL defaults,
/// with the file and hashed directory separately controlled by the environment.
pub(super) fn custom_roots(
    catalog: bool,
) -> Result<Option<Vec<reqwest::Certificate>>, ProviderError> {
    let configured = |name| {
        std::env::var_os(name)
            .filter(|path| !path.is_empty())
            .map(PathBuf::from)
    };
    let file = configured("SSL_CERT_FILE");
    let directory = configured("SSL_CERT_DIR");
    if catalog {
        let default_file = [
            "/etc/ssl/cert.pem",
            "/etc/ssl/certs/ca-certificates.crt",
            "/etc/pki/tls/certs/ca-bundle.crt",
        ]
        .iter()
        .map(Path::new)
        .find(|path| path.is_file());
        if file.is_none() && directory.is_none() && default_file.is_none() {
            return Ok(None);
        }
        let mut roots = file
            .as_deref()
            .or(default_file)
            .and_then(|path| load_certificates(path).ok())
            .unwrap_or_default();
        let directories = directory.map_or_else(
            || vec![PathBuf::from("/etc/ssl/certs")],
            |paths| std::env::split_paths(&paths).collect(),
        );
        for directory in directories {
            roots.extend(directory_certificates(&directory));
        }
        return Ok(Some(roots));
    }

    if let Some(path) = file {
        return load_certificates(&path).map(Some);
    }
    Ok(directory.as_deref().map(directory_certificates))
}

fn load_certificates(path: &Path) -> Result<Vec<reqwest::Certificate>, ProviderError> {
    let pem = fs::read(path).map_err(|error| {
        let kind = match error.kind() {
            io::ErrorKind::NotFound => "FileNotFoundError",
            io::ErrorKind::PermissionDenied => "PermissionError",
            _ => "OSError",
        };
        let reason = crate::os_reason(&error);
        let message = error
            .raw_os_error()
            .map_or(reason.clone(), |errno| format!("[Errno {errno}] {reason}"));
        ProviderError::new(kind, message)
    })?;
    let invalid = || {
        ProviderError::new(
            "SSLError",
            "[X509: NO_CERTIFICATE_OR_CRL_FOUND] no certificate or crl found",
        )
    };
    let roots = reqwest::Certificate::from_pem_bundle(&pem).map_err(|_| invalid())?;
    if roots.is_empty() {
        return Err(invalid());
    }
    Ok(roots)
}

fn directory_certificates(directory: &Path) -> Vec<reqwest::Certificate> {
    fs::read_dir(directory)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let (hash, index) = name.to_str()?.split_once('.')?;
            if hash.len() != 8
                || index.is_empty()
                || !hash
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
                || !index.bytes().all(|byte| byte.is_ascii_digit())
            {
                return None;
            }
            load_certificates(&entry.path()).ok()
        })
        .flatten()
        .collect()
}

pub(super) type ResponseBody = Pin<Box<dyn AsyncBufRead + Send>>;

pub(super) async fn body(response: reqwest::Response) -> io::Result<ResponseBody> {
    let encodings: Vec<_> = response
        .headers()
        .get_all(CONTENT_ENCODING)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|header| header.split(','))
        .map(|coding| coding.trim().to_ascii_lowercase())
        .filter(|coding| matches!(coding.as_str(), "gzip" | "deflate" | "zstd"))
        .collect();
    if encodings.len() > 5 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Cannot apply more than 5 content encodings.",
        ));
    }

    let stream = response.bytes_stream().map_err(io::Error::other);
    let mut reader: ResponseBody = Box::pin(StreamReader::new(stream));
    if !encodings.is_empty() && reader.fill_buf().await?.is_empty() {
        return Ok(reader);
    }
    for coding in encodings.iter().rev() {
        reader = match coding.as_str() {
            "gzip" => Box::pin(BufReader::new(GzipDecoder::new(reader))),
            "deflate" => deflate_reader(reader).await?,
            "zstd" => {
                let mut decoder = ZstdDecoder::new(reader);
                decoder.multiple_members(true);
                Box::pin(BufReader::new(decoder))
            }
            _ => unreachable!("recognized encoding"),
        };
    }
    Ok(reader)
}

async fn deflate_reader(mut reader: ResponseBody) -> io::Result<ResponseBody> {
    let mut bytes = [0; 2];
    let mut used = 0;
    while used < bytes.len() {
        let read = reader.read(&mut bytes[used..]).await?;
        if read == 0 {
            break;
        }
        used += read;
    }
    let zlib = used == 2
        && bytes[0] & 0x0f == 8
        && bytes[0] >> 4 <= 7
        && u16::from_be_bytes(bytes).is_multiple_of(31);
    let input = BufReader::new(Cursor::new(bytes[..used].to_vec()).chain(reader));
    if zlib {
        Ok(Box::pin(BufReader::new(ZlibDecoder::new(input))))
    } else {
        Ok(Box::pin(BufReader::new(DeflateDecoder::new(input))))
    }
}

pub(super) fn io_cause(error: &reqwest::Error) -> Option<&io::Error> {
    let mut cause = std::error::Error::source(error);
    while let Some(source) = cause {
        if let Some(io_error) = source.downcast_ref::<io::Error>() {
            return Some(io_error);
        }
        cause = source.source();
    }
    None
}

pub(super) fn is_timeout(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::TimedOut
        || error
            .get_ref()
            .and_then(|source| source.downcast_ref::<reqwest::Error>())
            .is_some_and(reqwest::Error::is_timeout)
}
