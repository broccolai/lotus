//! Exact layouts for the catalog-signed 26100.10248 images. Only the low
//! revision words, matching UTF-16 decimal text and PE checksum may vary.
//! Never infer mutable ranges from an unverified image.
use sha2::{Digest, Sha256};

const REFERENCE: u16 = 10248;

pub(super) struct Layout {
    pub(super) size: usize,
    checksum: usize,
    reference_checksum: u32,
    file_revision: usize,
    text: [usize; 2],
}

impl Layout {
    pub(super) fn for_file(file: &str) -> Option<Self> {
        let (size, checksum, reference_checksum, file_revision, text) = match file {
            "twinui.dll" => (
                5_337_088,
                0x158,
                0x0051_e3f5,
                0x0050_55bc,
                [0x0050_56da, 0x0050_58aa],
            ),
            "twinui.pcshell.dll" => (
                10_362_880,
                0x158,
                0x009e_e5ae,
                0x009c_95cc,
                [0x009c_96fa, 0x009c_98f2],
            ),
            "Windows.ImmersiveShell.ServiceProvider.dll" => (
                987_136,
                0x168,
                0x000f_c0c8,
                0x000e_d0e4,
                [0x000e_d242, 0x000e_d47e],
            ),
            "win32kfull.sys" => (
                4_431_872,
                0x150,
                0x0044_2c4e,
                0x0041_7094,
                [0x0041_71e6, 0x0041_73ce],
            ),
            _ => return None,
        };
        Some(Self {
            size,
            checksum,
            reference_checksum,
            file_revision,
            text,
        })
    }

    // This scratch copy never goes back to disk or into the loader. Catalog
    // verification uses the original open file, including its actual revision.
    pub(super) fn matches(&self, bytes: &mut [u8], expected: [u8; 32]) -> bool {
        if bytes.len() != self.size {
            return false;
        }
        let pos = self.file_revision;
        let revision = u16::from_le_bytes([bytes[pos], bytes[pos + 1]]);
        if revision <= REFERENCE || bytes[pos + 8..pos + 10] != revision.to_le_bytes() {
            return false;
        }
        let digits = revision.to_string();
        for offset in self.text {
            for (i, (digit, original)) in digits.bytes().zip(b"10248").enumerate() {
                let at = offset + i * 2;
                if bytes[at..at + 2] != [digit, 0] {
                    return false;
                }
                bytes[at] = *original;
            }
        }
        for at in [pos, pos + 8] {
            bytes[at..at + 2].copy_from_slice(&REFERENCE.to_le_bytes());
        }
        if bytes[self.checksum..self.checksum + 4]
            != self.checksum_for(revision).to_le_bytes()
        {
            return false;
        }
        bytes[self.checksum..self.checksum + 4]
            .copy_from_slice(&self.reference_checksum.to_le_bytes());
        Sha256::digest(bytes).as_slice() == expected
    }

    // The PE checksum is the folded word sum plus file length. Both the
    // binary revision and its five digits occur twice in these images.
    fn checksum_for(&self, revision: u16) -> u32 {
        let sum = |v: u16| u32::from(v) + v.to_string().bytes().map(u32::from).sum::<u32>();
        let size = u32::try_from(self.size).expect("fixed image length fits u32");
        let mut words =
            self.reference_checksum - size + 2 * sum(revision) - 2 * sum(REFERENCE);
        while words > 0xffff {
            words = (words & 0xffff) + (words >> 16);
        }
        words + size
    }
}
