use pepeunit_client::{ClientBuilder, MqttOptions, PepeunitClient};
use std::{io, path::PathBuf};

pub struct MediaTools {
    pub ffprobe: PathBuf,
    pub ffmpeg: PathBuf,
    #[cfg(feature = "portable")]
    _backing: portable::Backing,
}

impl MediaTools {
    pub fn load() -> io::Result<Self> {
        #[cfg(not(feature = "portable"))]
        return Ok(Self {
            ffprobe: "ffprobe".into(),
            ffmpeg: "ffmpeg".into(),
        });

        #[cfg(feature = "portable")]
        portable::extract_media()
    }
}

pub fn build_client(builder: ClientBuilder) -> pepeunit_client::Result<PepeunitClient> {
    let options = MqttOptions::default();
    #[cfg(feature = "portable")]
    if portable::needs_bundled_roots() {
        use pepeunit_client::{PepeunitMqttClient, PepeunitRestClient};

        return builder
            .mqtt_transport(PepeunitMqttClient::with_additional_roots(
                options,
                portable::ROOTS,
            )?)
            .rest_transport(PepeunitRestClient::with_additional_roots(portable::ROOTS)?)
            .build();
    }

    builder.enable_mqtt(options).build()
}

#[cfg(feature = "portable")]
mod portable {
    use super::MediaTools;
    use rustix::{
        fs::{MemfdFlags, memfd_create},
        io::Errno,
    };
    use std::{
        env,
        fs::{self, File},
        io,
        os::{
            fd::AsRawFd,
            unix::fs::{OpenOptionsExt, PermissionsExt},
        },
        path::{Path, PathBuf},
    };

    pub const ROOTS: &[u8] = include_bytes!(concat!(
        env!("MP4_STREAMING_BUNDLE_DIR"),
        "/ca-certificates.crt"
    ));
    const MEDIA: &[u8] = include_bytes!(concat!(env!("MP4_STREAMING_BUNDLE_DIR"), "/media.tar.xz"));

    pub(super) enum Backing {
        Memory { _ffprobe: File, _ffmpeg: File },
        Temporary { _directory: tempfile::TempDir },
    }

    pub fn extract_media() -> io::Result<MediaTools> {
        // The descriptors survive until exec resolves the path and then close in the child.
        if let (Ok((ffprobe, mut probe)), Ok((ffmpeg, mut decode))) =
            (memory_file("ffprobe"), memory_file("ffmpeg"))
        {
            unpack(&mut probe, &mut decode)?;
            return Ok(MediaTools {
                ffprobe,
                ffmpeg,
                _backing: Backing::Memory {
                    _ffprobe: probe,
                    _ffmpeg: decode,
                },
            });
        }

        let directory = tempfile::Builder::new()
            .prefix("mp4-streaming-")
            .tempdir_in(env::temp_dir().canonicalize()?)?;
        let (ffprobe, mut probe) = temporary_file(directory.path(), "ffprobe")?;
        let (ffmpeg, mut decode) = temporary_file(directory.path(), "ffmpeg")?;
        unpack(&mut probe, &mut decode)?;
        Ok(MediaTools {
            ffprobe,
            ffmpeg,
            _backing: Backing::Temporary {
                _directory: directory,
            },
        })
    }

    fn memory_file(name: &str) -> io::Result<(PathBuf, File)> {
        let flags = MemfdFlags::CLOEXEC;
        let descriptor = match memfd_create(name, flags | MemfdFlags::EXEC) {
            Err(Errno::INVAL) => memfd_create(name, flags),
            result => result,
        }?;
        let path = PathBuf::from(format!("/proc/self/fd/{}", descriptor.as_raw_fd()));
        let file = File::from(descriptor);
        if !path.is_file() || file.metadata()?.permissions().mode() & 0o100 == 0 {
            return Err(io::Error::other("Executable memory files are unavailable"));
        }
        file.set_permissions(fs::Permissions::from_mode(0o500))?;
        Ok((path, file))
    }

    fn temporary_file(directory: &Path, name: &str) -> io::Result<(PathBuf, File)> {
        let path = directory.join(name);
        let file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o700)
            .open(&path)?;
        Ok((path, file))
    }

    fn unpack(probe: &mut File, decode: &mut File) -> io::Result<()> {
        let mut probe = Some(probe);
        let mut decode = Some(decode);
        let mut archive = tar::Archive::new(lzma_rust2::XzReader::new(MEDIA, false));
        for entry in archive.entries()? {
            let mut entry = entry?;
            let path = entry.path()?;
            let output = if entry.header().entry_type().is_file() && path == Path::new("ffprobe") {
                probe.take()
            } else if entry.header().entry_type().is_file() && path == Path::new("ffmpeg") {
                decode.take()
            } else {
                None
            };
            let Some(file) = output else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "Unexpected entry in the embedded media archive: {}",
                        path.display()
                    ),
                ));
            };
            io::copy(&mut entry, file)?;
        }
        io::copy(&mut archive.into_inner(), &mut io::sink())?;
        if probe.is_some() || decode.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "The embedded media archive must contain both ffmpeg and ffprobe",
            ));
        }
        Ok(())
    }

    pub fn needs_bundled_roots() -> bool {
        if env::var_os("SSL_CERT_FILE").is_some() || env::var_os("SSL_CERT_DIR").is_some() {
            return false;
        }

        let probe = openssl_probe::probe();
        let has_bundle = probe
            .cert_file
            .and_then(|file| file.metadata().ok())
            .is_some_and(|metadata| metadata.is_file() && metadata.len() > 0);
        !has_bundle && !probe.cert_dir.iter().any(|dir| has_hashed_cert(dir))
    }

    fn has_hashed_cert(directory: &Path) -> bool {
        fs::read_dir(directory).is_ok_and(|entries| {
            entries.filter_map(Result::ok).any(|entry| {
                let name = entry.file_name();
                let Some((hash, suffix)) = name.as_encoded_bytes().split_at_checked(8) else {
                    return false;
                };
                hash.iter().all(u8::is_ascii_hexdigit)
                    && suffix.strip_prefix(b".").is_some_and(|index| {
                        !index.is_empty() && index.iter().all(u8::is_ascii_digit)
                    })
                    && entry.path().is_file()
            })
        })
    }
}
