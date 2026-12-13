#pragma once

#include "../../rds_group_decoder.h"

#include <cstdint>
#include <optional>

// Accumulates raw 3-byte S610 RDS blocks into complete 4-block groups and
// delegates decoding to the shared RdsGroupDecoder.
class S610RdsDecoder {
public:
    explicit S610RdsDecoder(const Logger &log) : decoder_(log) {}

    void reset();

    // Patch strings refer to decoder storage until the next process_block() or reset().
    std::optional<radio_state_patch_t> process_block(uint16_t data, uint8_t block_type, uint8_t errors);

private:
    uint16_t blocks_[4] = {};
    bool have_block_[4] = {};
    RdsGroupDecoder decoder_;
};
