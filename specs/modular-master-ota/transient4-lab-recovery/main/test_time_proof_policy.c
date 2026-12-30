#include "time_proof_policy.h"
#include <assert.h>
int main(void) {
    uint64_t signed_time=1800000000, handoff=1800000600;
    assert(tr4_time_statement_range(signed_time,signed_time));
    assert(tr4_time_wall_range(1800000601,signed_time,handoff));
    assert(!tr4_time_wall_range(1800000599,signed_time,handoff));
    assert(!tr4_time_wall_range(signed_time-1,signed_time,handoff));
    assert(!tr4_time_statement_range(signed_time,signed_time+1));
    assert(!tr4_time_wall_range(UINT64_C(4102444800),signed_time,handoff));
    return 0;
}
