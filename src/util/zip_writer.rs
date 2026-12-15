/// Pure-Rust STORE-mode ZIP archive builder (PKWARE APPNOTE compatible).
/// Uses zero external dependencies and IEEE 802.3 CRC-32.
pub struct ZipBuilder {
    files: Vec<ZipEntry>,
}

struct ZipEntry {
    name: String,
    data: Vec<u8>,
    crc32: u32,
}

impl ZipBuilder {
    pub fn new() -> Self {
        Self { files: Vec::new() }
    }

    pub fn add_file(&mut self, name: impl Into<String>, data: impl AsRef<[u8]>) {
        let bytes = data.as_ref().to_vec();
        let crc = crc32_ieee(&bytes);
        self.files.push(ZipEntry {
            name: name.into(),
            data: bytes,
            crc32: crc,
        });
    }

    pub fn finish(self) -> Vec<u8> {
        let mut out = Vec::new();
        let mut central_dir = Vec::new();
        let count = self.files.len() as u16;

        for entry in &self.files {
            let local_offset = out.len() as u32;
            let name_bytes = entry.name.as_bytes();
            let name_len = name_bytes.len() as u16;
            let size = entry.data.len() as u32;

            // Local file header (30 bytes + name)
            out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
            out.extend_from_slice(&20u16.to_le_bytes()); // version needed
            out.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 flag
            out.extend_from_slice(&0u16.to_le_bytes()); // method: STORE (0)
            out.extend_from_slice(&0u16.to_le_bytes()); // mod time
            out.extend_from_slice(&0x5421u16.to_le_bytes()); // mod date
            out.extend_from_slice(&entry.crc32.to_le_bytes());
            out.extend_from_slice(&size.to_le_bytes()); // compressed
            out.extend_from_slice(&size.to_le_bytes()); // uncompressed
            out.extend_from_slice(&name_len.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes()); // extra len
            out.extend_from_slice(name_bytes);
            out.extend_from_slice(&entry.data);

            // Central directory header (46 bytes + name)
            central_dir.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            central_dir.extend_from_slice(&0x031eu16.to_le_bytes()); // version made by (Unix)
            central_dir.extend_from_slice(&20u16.to_le_bytes()); // version needed
            central_dir.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 flag
            central_dir.extend_from_slice(&0u16.to_le_bytes()); // method: STORE
            central_dir.extend_from_slice(&0u16.to_le_bytes()); // mod time
            central_dir.extend_from_slice(&0x5421u16.to_le_bytes()); // mod date
            central_dir.extend_from_slice(&entry.crc32.to_le_bytes());
            central_dir.extend_from_slice(&size.to_le_bytes());
            central_dir.extend_from_slice(&size.to_le_bytes());
            central_dir.extend_from_slice(&name_len.to_le_bytes());
            central_dir.extend_from_slice(&0u16.to_le_bytes()); // extra len
            central_dir.extend_from_slice(&0u16.to_le_bytes()); // comment len
            central_dir.extend_from_slice(&0u16.to_le_bytes()); // disk start
            central_dir.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
            central_dir.extend_from_slice(&(0o100644u32 << 16).to_le_bytes()); // external attrs
            central_dir.extend_from_slice(&local_offset.to_le_bytes());
            central_dir.extend_from_slice(name_bytes);
        }

        let cd_offset = out.len() as u32;
        let cd_size = central_dir.len() as u32;
        out.extend_from_slice(&central_dir);

        // End of Central Directory (22 bytes)
        out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // disk number
        out.extend_from_slice(&0u16.to_le_bytes()); // cd start disk
        out.extend_from_slice(&count.to_le_bytes()); // entries on disk
        out.extend_from_slice(&count.to_le_bytes()); // total entries
        out.extend_from_slice(&cd_size.to_le_bytes());
        out.extend_from_slice(&cd_offset.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // comment len

        out
    }
}

impl Default for ZipBuilder {
    fn default() -> Self {
        Self::new()
    }
}

pub fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_valid_zip_with_crc32() {
        assert_eq!(crc32_ieee(b"123456789"), 0xcbf4_3926);

        let mut zb = ZipBuilder::new();
        zb.add_file("demo/hello.txt", b"hello world");
        zb.add_file("demo/sub/a.json", br#"{"ok":true}"#);
        let bytes = zb.finish();

        // Starts with PK\x03\x04 and ends with EOCD signature PK\x05\x06
        assert_eq!(&bytes[0..4], b"PK\x03\x04");
        let eocd_start = bytes.len() - 22;
        assert_eq!(&bytes[eocd_start..eocd_start + 4], b"PK\x05\x06");
        assert_eq!(
            u16::from_le_bytes([bytes[eocd_start + 10], bytes[eocd_start + 11]]),
            2
        );
    }
}
