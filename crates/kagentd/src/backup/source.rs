//! A backup to read, encrypted or not: opened once and read as often as needed, always the same file.

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use flate2::bufread::GzDecoder;

use super::collect::open;
use super::locked::Lock;

pub struct Source<'a> {
    file: File,
    lock: Option<&'a Lock>,
}

pub type Archive<'a> = tar::Archive<GzDecoder<BufReader<Box<dyn Read + 'a>>>>;

impl<'a> Source<'a> {
    pub fn new(path: &Path, lock: Option<&'a Lock>) -> Result<Self, String> {
        Ok(Self { file: open(path).map_err(|e| format!("cannot be read: {e}"))?, lock })
    }

    pub fn archive(&mut self) -> Result<Archive<'_>, String> {
        let from: Box<dyn Read + '_> = match self.lock {
            Some(l) => Box::new(l.open(&self.file).map_err(|e| format!("gpg: {e}"))?),
            None => {
                self.file.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
                Box::new(&mut self.file)
            }
        };
        Ok(tar::Archive::new(GzDecoder::new(BufReader::new(from))))
    }

    pub fn is_locked(&self) -> bool {
        self.lock.is_some()
    }
}

/// To the end: the sum gzip keeps is compared there, `gpg` says there whether all was right, and nothing may stand after it.
pub fn finish(a: Archive) -> std::io::Result<()> {
    let mut gz = a.into_inner();
    std::io::copy(&mut gz, &mut std::io::sink())?;
    if std::io::copy(&mut gz.into_inner(), &mut std::io::sink())? > 0 {
        return Err(std::io::Error::other("something stands after its end"));
    }
    Ok(())
}
