//! Samsung Exynos S610 raw 3-byte RDS block assembler feeding [`RdsGroupDecoder`].

use crate::backend::v4l2_exynos::controls;
use crate::log::Logger;
use crate::protocol::state::RadioStatePatch;
use crate::rds::group_decoder::RdsGroupDecoder;

pub struct S610RdsDecoder {
    blocks: [u16; 4],
    have_block: [bool; 4],
    decoder: RdsGroupDecoder,
}

impl S610RdsDecoder {
    pub fn new(log: Logger) -> Self {
        Self {
            blocks: [0; 4],
            have_block: [false; 4],
            decoder: RdsGroupDecoder::new(log),
        }
    }

    pub fn reset(&mut self) {
        self.blocks = [0; 4];
        self.have_block = [false; 4];
        self.decoder.reset();
    }

    pub fn process_block(
        &mut self,
        data: u16,
        block_type: u8,
        errors: u8,
    ) -> Option<RadioStatePatch> {
        // Reject any block with error-correction bits to avoid false-positive CRC
        // passes on PI, ECC, and text segments, and reset the in-flight group.
        if errors != 0 {
            self.have_block = [false; 4];
            return None;
        }

        if block_type == controls::S610_RDS_BLK_A {
            self.have_block = [false; 4];
            self.blocks[0] = data;
            self.have_block[0] = true;
            return None;
        }

        if !self.have_block[0] {
            return None;
        }

        if block_type == controls::S610_RDS_BLK_B {
            self.blocks[1] = data;
            self.have_block[1] = true;
            return None;
        }

        if !self.have_block[1] {
            self.have_block = [false; 4];
            return None;
        }

        if block_type == controls::S610_RDS_BLK_C || block_type == controls::S610_RDS_BLK_C_PRIME {
            self.blocks[2] = data;
            self.have_block[2] = true;
            return None;
        }

        if block_type == controls::S610_RDS_BLK_D {
            self.blocks[3] = data;
            self.have_block[3] = true;
            let have_c = self.have_block[2];
            let have_d = self.have_block[3];
            let [a, b, c, d] = self.blocks;
            self.have_block = [false; 4];
            return self.decoder.process_group(a, b, c, d, have_c, have_d);
        }

        None
    }
}
