#pragma once
#include <stdbool.h>
#include <stdint.h>

// A proof may precede a later handoff. Its signature establishes provenance,
// while the advancing wall clock must independently meet the handoff floor.
static inline bool tr4_time_statement_range(uint64_t signed_time,uint64_t floor) {
    return floor>=UINT64_C(1577836800)&&floor<UINT64_C(4102444800)&&
        signed_time>=floor&&signed_time<UINT64_C(4102444800);
}
static inline bool tr4_time_wall_range(uint64_t now,uint64_t signed_time,uint64_t handoff_floor) {
    return now>=signed_time&&now>=handoff_floor&&now<UINT64_C(4102444800);
}
