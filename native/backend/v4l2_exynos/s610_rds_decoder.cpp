#include "s610_rds_decoder.h"

#include "s610_fm_controls.h"

#include <cstring>

void S610RdsDecoder::reset() {
    std::memset(blocks_, 0, sizeof(blocks_));
    std::memset(have_block_, 0, sizeof(have_block_));
    decoder_.reset();
}

std::optional<radio_state_patch_t> S610RdsDecoder::process_block(
        const uint16_t data,
        const uint8_t block_type,
        const uint8_t errors
) {
    // Reject any block with error-correction bits to avoid false-positive CRC
    // passes on PI, ECC, and text segments, and reset the in-flight group.
    if (errors != 0) {
        std::memset(have_block_, 0, sizeof(have_block_));
        return std::nullopt;
    }

    if (block_type == kS610RdsBlkA) {
        std::memset(have_block_, 0, sizeof(have_block_));
        blocks_[0] = data;
        have_block_[0] = true;
        return std::nullopt;
    }

    if (!have_block_[0]) {
        return std::nullopt;
    }

    if (block_type == kS610RdsBlkB) {
        blocks_[1] = data;
        have_block_[1] = true;
        return std::nullopt;
    }

    if (!have_block_[1]) {
        std::memset(have_block_, 0, sizeof(have_block_));
        return std::nullopt;
    }

    if (block_type == kS610RdsBlkC || block_type == kS610RdsBlkCPrime) {
        blocks_[2] = data;
        have_block_[2] = true;
        return std::nullopt;
    }

    if (block_type == kS610RdsBlkD) {
        blocks_[3] = data;
        have_block_[3] = true;
        const bool have_c = have_block_[2];
        const bool have_d = have_block_[3];
        const uint16_t a = blocks_[0];
        const uint16_t b = blocks_[1];
        const uint16_t c = blocks_[2];
        const uint16_t d = blocks_[3];
        std::memset(have_block_, 0, sizeof(have_block_));
        return decoder_.process_group(a, b, c, d, have_c, have_d);
    }

    return std::nullopt;
}
