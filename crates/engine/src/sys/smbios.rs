//! The SMBIOS tables, read once through `GetSystemFirmwareTable` and parsed
//! without trusting any length in them. Serial numbers, UUIDs and asset tags
//! are never read (02 §7).

use windows::Win32::System::SystemInformation::{GetSystemFirmwareTable, RSMB};

use crate::profile::{failed, ProbeResult};

/// The raw table, without the 8-byte `RawSMBIOSData` header.
pub(crate) struct Smbios {
    data: Vec<u8>,
}

/// One structure: its type, the formatted area (header included) and its strings.
pub(crate) struct Structure<'a> {
    pub kind: u8,
    formatted: &'a [u8],
    strings: Vec<&'a [u8]>,
}

impl Smbios {
    pub(crate) fn read() -> ProbeResult<Self> {
        // SAFETY: the first call asks for the size, the second fills a buffer
        // of exactly that size.
        let raw = unsafe {
            let size = GetSystemFirmwareTable(RSMB, 0, None);
            if size == 0 {
                return Err(windows::core::Error::from_thread().into());
            }
            let mut buffer = vec![0u8; size as usize];
            let written = GetSystemFirmwareTable(RSMB, 0, Some(&mut buffer));
            if written == 0 || written > size {
                return Err(failed("SMBIOS table changed size while being read"));
            }
            buffer.truncate(written as usize);
            buffer
        };
        Self::from_raw(&raw)
    }

    /// Parses a `RawSMBIOSData` buffer (header + table).
    pub(crate) fn from_raw(raw: &[u8]) -> ProbeResult<Self> {
        let header = raw
            .get(..8)
            .ok_or_else(|| failed("SMBIOS data is shorter than its header"))?;
        let length = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
        let data = raw
            .get(8..8 + length)
            .ok_or_else(|| failed("SMBIOS table is shorter than its declared length"))?;
        Ok(Self {
            data: data.to_vec(),
        })
    }

    pub(crate) fn structures(&self) -> Vec<Structure<'_>> {
        let mut found = Vec::new();
        let mut offset = 0usize;
        while offset + 4 <= self.data.len() {
            let kind = self.data[offset];
            let length = self.data[offset + 1] as usize;
            if length < 4 || offset + length > self.data.len() {
                break;
            }
            let formatted = &self.data[offset..offset + length];
            // Strings follow the formatted area and end with a double null.
            let mut strings = Vec::new();
            let mut cursor = offset + length;
            let mut start = cursor;
            let mut terminated = false;
            while cursor < self.data.len() {
                if self.data[cursor] == 0 {
                    if cursor == start {
                        // An empty string ends the set (also when no strings exist).
                        cursor += if strings.is_empty() && self.data.get(cursor + 1) == Some(&0) {
                            2
                        } else {
                            1
                        };
                        terminated = true;
                        break;
                    }
                    strings.push(&self.data[start..cursor]);
                    start = cursor + 1;
                }
                cursor += 1;
            }
            if !terminated {
                break;
            }
            found.push(Structure {
                kind,
                formatted,
                strings,
            });
            if kind == 127 {
                break;
            }
            offset = cursor;
        }
        found
    }
}

impl Structure<'_> {
    pub(crate) fn byte(&self, offset: usize) -> Option<u8> {
        self.formatted.get(offset).copied()
    }

    pub(crate) fn word(&self, offset: usize) -> Option<u16> {
        let bytes = self.formatted.get(offset..offset + 2)?;
        Some(u16::from_le_bytes([bytes[0], bytes[1]]))
    }

    pub(crate) fn dword(&self, offset: usize) -> Option<u32> {
        let bytes = self.formatted.get(offset..offset + 4)?;
        Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    /// The string a byte at `offset` points to (1-based; 0 means none).
    pub(crate) fn string(&self, offset: usize) -> Option<String> {
        let index = self.byte(offset)? as usize;
        let bytes = self.strings.get(index.checked_sub(1)?)?;
        crate::sys::clean(&String::from_utf8_lossy(bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(table: &[u8]) -> Vec<u8> {
        let mut raw = vec![0, 3, 4, 0];
        raw.extend_from_slice(&(table.len() as u32).to_le_bytes());
        raw.extend_from_slice(table);
        raw
    }

    #[test]
    fn parses_structures_with_and_without_strings() {
        let mut table = Vec::new();
        // Type 1, length 8, handle 1, manufacturer = string 1, product = string 2.
        table.extend_from_slice(&[1, 8, 1, 0, 1, 2, 0, 0]);
        table.extend_from_slice(b"Maker\0Model X\0\0");
        // Type 3 without strings.
        table.extend_from_slice(&[3, 6, 2, 0, 0, 9]);
        table.extend_from_slice(&[0, 0]);
        table.extend_from_slice(&[127, 4, 3, 0, 0, 0]);
        let smbios = Smbios::from_raw(&raw(&table)).unwrap();
        let structures = smbios.structures();
        assert_eq!(structures.len(), 3);
        assert_eq!(structures[0].string(4).as_deref(), Some("Maker"));
        assert_eq!(structures[0].string(5).as_deref(), Some("Model X"));
        assert_eq!(structures[0].string(6), None);
        assert_eq!(structures[1].kind, 3);
        assert_eq!(structures[1].byte(5), Some(9));
        assert_eq!(structures[2].kind, 127);
    }

    #[test]
    fn stops_at_truncated_data() {
        let table = [17, 40, 1, 0, 0];
        let smbios = Smbios::from_raw(&raw(&table)).unwrap();
        assert!(smbios.structures().is_empty());
        assert!(Smbios::from_raw(&[0, 3, 4, 0, 99, 0, 0, 0]).is_err());
    }
}
