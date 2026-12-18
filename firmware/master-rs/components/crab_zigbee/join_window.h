#ifndef CRAB_ZIGBEE_JOIN_WINDOW_H
#define CRAB_ZIGBEE_JOIN_WINDOW_H

#include <stdbool.h>
#include <stdint.h>

enum { JOIN_WINDOW_MS = 60000, JOIN_RETRY_MS = 4000 };

enum join_action { JOIN_NOTHING, JOIN_START_STEERING, JOIN_CANCEL_STEERING };

/* Driven by the caller's monotonic tick counter. The window and the SDK's in-flight
 * operation are deliberately independent: an expired window must not start another
 * attempt, but neither expiration nor a cancellation request proves that RF ended. */
struct join_window {
    uint32_t opened_at;
    uint32_t failed_at;
    bool open;
    bool waiting_to_retry;
    bool steering;
    bool cancel_requested;
    bool cancel_pending;
};

static inline bool join_window_busy(const struct join_window *window) {
    return window->open || window->steering || window->cancel_pending;
}

static inline bool join_window_begin(struct join_window *window, uint32_t now) {
    if (join_window_busy(window)) return false;
    *window = (struct join_window){ .opened_at = now, .open = true };
    return true;
}

static inline void join_window_close(struct join_window *window) {
    window->open = false;
    window->waiting_to_retry = false;
}

static inline bool join_window_expire(struct join_window *window, uint32_t now, uint32_t limit) {
    if (!window->open || (uint32_t)(now - window->opened_at) < limit) return false;
    join_window_close(window);
    return true;
}

static inline enum join_action join_window_next(
    struct join_window *window, uint32_t now, uint32_t retry_delay, bool ready) {
    if (!window->open) {
        if (window->steering && !window->cancel_requested) {
            window->cancel_requested = true;
            window->cancel_pending = true;
            return JOIN_CANCEL_STEERING;
        }
        return JOIN_NOTHING;
    }
    if (!ready || window->steering || window->cancel_pending ||
        (window->waiting_to_retry && (uint32_t)(now - window->failed_at) < retry_delay)) {
        return JOIN_NOTHING;
    }
    window->waiting_to_retry = false;
    window->steering = true;
    return JOIN_START_STEERING;
}

/* Also used for the immediate SDK return when a start request was not accepted. */
static inline void join_window_failed(struct join_window *window, uint32_t now) {
    if (!window->steering) return;
    window->steering = false;
    if (window->open) {
        window->failed_at = now;
        window->waiting_to_retry = true;
    }
}

static inline void join_window_joined(struct join_window *window) {
    // Successful association is terminal even if the cancel acknowledgement never arrives.
    *window = (struct join_window){0};
}

/* Absent/unsuccessful cancellation isn't proof that a steering operation ended. */
static inline void join_window_cancelled(struct join_window *window, bool stopped) {
    if (!window->cancel_pending) return;
    window->cancel_pending = false;
    if (stopped) window->steering = false;
}

#endif
