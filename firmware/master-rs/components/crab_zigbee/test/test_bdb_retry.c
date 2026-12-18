#include <assert.h>
#include <stdio.h>
#include "../bdb_retry.h"

int main(void) {
    struct bdb_retry retry = {0};
    assert(!bdb_retry_take(&retry));
    for (unsigned i = 1; i <= BDB_RETRY_MAX; ++i) {
        assert(bdb_retry_after_failure(&retry) == BDB_RETRY_SCHEDULE);
        assert(retry.scheduled == i);
        assert(bdb_retry_after_failure(&retry) == BDB_RETRY_ALREADY_SCHEDULED);
        assert(bdb_retry_take(&retry));
        assert(!bdb_retry_take(&retry));
    }
    assert(bdb_retry_after_failure(&retry) == BDB_RETRY_EXHAUSTED);
    assert(!bdb_retry_take(&retry));
    puts("Zigbee BDB recovery: three attempts, no overlapping retry, cancel on success");
}
