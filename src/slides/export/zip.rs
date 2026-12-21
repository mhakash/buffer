//! A minimal zip writer (deflate), enough for an Office document.

use std::io::Write;

use flate2::{Compression, write::DeflateEncoder};

#[derive(Default)]
pub struct Zip {
    out: Vec<u8>,
    central: Vec<u8>,
    count: u16,
}

impl Zip {
    pub fn add(&mut self, name: &str, data: &[u8]) -> std::io::Result<()> {
        let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
        enc.write_all(data)?;
        let packed = enc.finish()?;
        let crc = crc32fast::hash(data);
        let offset = self.out.len() as u32;
        // Version 2.0, UTF-8 names, deflate, 1980-01-01 00:00.
        let common = |b: &mut Vec<u8>| {
            b.extend_from_slice(&20u16.to_le_bytes());
            b.extend_from_slice(&0x0800u16.to_le_bytes());
            b.extend_from_slice(&8u16.to_le_bytes());
            b.extend_from_slice(&0u16.to_le_bytes());
            b.extend_from_slice(&0x21u16.to_le_bytes());
            b.extend_from_slice(&crc.to_le_bytes());
            b.extend_from_slice(&(packed.len() as u32).to_le_bytes());
            b.extend_from_slice(&(data.len() as u32).to_le_bytes());
            b.extend_from_slice(&(name.len() as u16).to_le_bytes());
            b.extend_from_slice(&0u16.to_le_bytes());
        };
        self.out.extend_from_slice(&0x04034b50u32.to_le_bytes());
        common(&mut self.out);
        self.out.extend_from_slice(name.as_bytes());
        self.out.extend_from_slice(&packed);

        self.central.extend_from_slice(&0x02014b50u32.to_le_bytes());
        self.central.extend_from_slice(&20u16.to_le_bytes());
        common(&mut self.central);
        // Comment length, disk, internal and external attributes, offset.
        self.central.extend_from_slice(&[0; 8]);
        self.central.extend_from_slice(&0u32.to_le_bytes()[..2]);
        self.central.extend_from_slice(&offset.to_le_bytes());
        self.central.extend_from_slice(name.as_bytes());
        self.count += 1;
        Ok(())
    }

    pub fn finish(mut self) -> Vec<u8> {
        let start = self.out.len() as u32;
        let size = self.central.len() as u32;
        self.out.extend_from_slice(&self.central);
        self.out.extend_from_slice(&0x06054b50u32.to_le_bytes());
        self.out.extend_from_slice(&[0; 4]);
        self.out.extend_from_slice(&self.count.to_le_bytes());
        self.out.extend_from_slice(&self.count.to_le_bytes());
        self.out.extend_from_slice(&size.to_le_bytes());
        self.out.extend_from_slice(&start.to_le_bytes());
        self.out.extend_from_slice(&0u16.to_le_bytes());
        self.out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_unzip() {
        let mut zip = Zip::default();
        zip.add("a.txt", b"hello hello hello").unwrap();
        zip.add("dir/b.xml", b"<x/>").unwrap();
        let bytes = zip.finish();
        let dir = std::env::temp_dir().join(format!("buffer-zip-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("t.zip");
        std::fs::write(&file, bytes).unwrap();
        let ok = std::process::Command::new("unzip")
            .args(["-o", "-q"])
            .arg(&file)
            .arg("-d")
            .arg(&dir)
            .status();
        if let Ok(status) = ok {
            assert!(status.success());
            assert_eq!(
                std::fs::read(dir.join("a.txt")).unwrap(),
                b"hello hello hello"
            );
            assert_eq!(std::fs::read(dir.join("dir/b.xml")).unwrap(), b"<x/>");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
