#ifndef CRAB_ZIGBEE_BDB_RETRY_H
#define CRAB_ZIGBEE_BDB_RETRY_H
#include <stdbool.h>

enum { BDB_RETRY_MAX = 3, BDB_RETRY_DELAY_MS = 1000 };

struct bdb_retry {
    unsigned scheduled;
    bool pending;
};

enum bdb_retry_action { BDB_RETRY_ALREADY_SCHEDULED, BDB_RETRY_SCHEDULE, BDB_RETRY_EXHAUSTED };

static inline enum bdb_retry_action bdb_retry_after_failure(struct bdb_retry *retry) {
    if (retry->pending) return BDB_RETRY_ALREADY_SCHEDULED;
    if (retry->scheduled >= BDB_RETRY_MAX) return BDB_RETRY_EXHAUSTED;
    ++retry->scheduled;
    retry->pending = true;
    return BDB_RETRY_SCHEDULE;
}

static inline bool bdb_retry_take(struct bdb_retry *retry) {
    bool pending = retry->pending;
    retry->pending = false;
    return pending;
}
#endif
