#ifndef TR4_LAB_JOURNAL_H
#define TR4_LAB_JOURNAL_H
#include "authority.h"
uint32_t tr4_lab_crc32(const uint8_t *,size_t);
bool tr4_lab_encode_anchor(const tr4_anchor *,uint8_t out[56]);
bool tr4_lab_next_record(const tr4_anchor *,const tr4_journal *,tr4_jphase,uint64_t current_boot,
    uint8_t out[4096],tr4_anchor *next,tr4_journal *next_journal);
#endif
