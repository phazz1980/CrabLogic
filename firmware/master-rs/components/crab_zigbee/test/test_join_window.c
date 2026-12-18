#include "../join_window.h"
#include <assert.h>
#include <stdio.h>

static enum join_action tick(struct join_window *window, uint32_t now, bool ready) {
    join_window_expire(window, now, JOIN_WINDOW_MS);
    return join_window_next(window, now, JOIN_RETRY_MS, ready);
}

static void retry_starts_four_seconds_after_failure(void) {
    struct join_window w = {0};
    assert(join_window_begin(&w, 100));
    assert(tick(&w, 100, true) == JOIN_START_STEERING);
    assert(tick(&w, 2600, true) == JOIN_NOTHING);
    assert(!join_window_begin(&w, 2600));

    join_window_failed(&w, 3000);
    assert(join_window_busy(&w));
    assert(tick(&w, 6999, true) == JOIN_NOTHING);
    assert(tick(&w, 7000, true) == JOIN_START_STEERING);
    assert(tick(&w, 7001, true) == JOIN_NOTHING);
    join_window_joined(&w);
    assert(!join_window_busy(&w));
    assert(tick(&w, 30000, true) == JOIN_NOTHING);
}

static void repeated_pulse_cannot_extend_the_window(void) {
    struct join_window w = {0};
    assert(join_window_begin(&w, 100));
    assert(tick(&w, 100, true) == JOIN_START_STEERING);
    join_window_failed(&w, 59000);

    assert(!join_window_begin(&w, 59900));
    assert(tick(&w, 60099, true) == JOIN_NOTHING);
    assert(join_window_busy(&w));
    assert(tick(&w, 60100, true) == JOIN_NOTHING);
    assert(!join_window_busy(&w));
    assert(tick(&w, 90000, true) == JOIN_NOTHING);
    assert(join_window_begin(&w, 90000));
    assert(tick(&w, 90000, true) == JOIN_START_STEERING);
}

static void startup_can_consume_the_window_without_starting_steering(void) {
    struct join_window w = {0};
    assert(join_window_begin(&w, 10));
    assert(tick(&w, 59999, false) == JOIN_NOTHING);
    assert(tick(&w, 60010, true) == JOIN_NOTHING);
    assert(!join_window_busy(&w));
}

static void expiry_requests_one_cancel_and_waits_for_the_sdk(void) {
    struct join_window w = {0};
    assert(join_window_begin(&w, 0));
    assert(tick(&w, 0, true) == JOIN_START_STEERING);
    assert(tick(&w, 59999, true) == JOIN_NOTHING);
    assert(tick(&w, 60000, true) == JOIN_CANCEL_STEERING);
    assert(tick(&w, 60001, true) == JOIN_NOTHING);
    assert(join_window_busy(&w));
    assert(!join_window_begin(&w, 61000));

    join_window_failed(&w, 61010); /* The steering signal can arrive before the cancel ack. */
    assert(join_window_busy(&w));
    join_window_cancelled(&w, true);
    assert(!join_window_busy(&w));
    assert(tick(&w, 70000, true) == JOIN_NOTHING);
    assert(join_window_begin(&w, 70000));
}

static void cancellation_failure_does_not_end_steering(void) {
    struct join_window w = {0};
    assert(join_window_begin(&w, 0));
    assert(tick(&w, 0, true) == JOIN_START_STEERING);
    assert(tick(&w, 60000, true) == JOIN_CANCEL_STEERING);
    join_window_cancelled(&w, false); /* rejected immediately, or a later failed cancel */
    assert(w.steering && join_window_busy(&w));
    assert(tick(&w, 72000, true) == JOIN_NOTHING);
    assert(!join_window_begin(&w, 72000));
    join_window_failed(&w, 73000);
    assert(!join_window_busy(&w));
}

static void disable_cancels_during_steering_but_not_during_a_pause(void) {
    struct join_window w = {0};
    assert(join_window_begin(&w, 0));
    assert(tick(&w, 0, true) == JOIN_START_STEERING);
    join_window_close(&w);
    assert(tick(&w, 10, true) == JOIN_CANCEL_STEERING);
    join_window_cancelled(&w, true);
    assert(!join_window_busy(&w));

    assert(join_window_begin(&w, 20));
    assert(tick(&w, 20, true) == JOIN_START_STEERING);
    join_window_failed(&w, 21);
    join_window_close(&w);
    assert(tick(&w, 10000, true) == JOIN_NOTHING);
    assert(!join_window_busy(&w));
}

static void success_can_beat_cancellation(void) {
    struct join_window w = {0};
    assert(join_window_begin(&w, 0));
    assert(tick(&w, 0, true) == JOIN_START_STEERING);
    assert(tick(&w, 60000, true) == JOIN_CANCEL_STEERING);
    join_window_joined(&w);
    assert(!join_window_busy(&w));
    assert(tick(&w, 60010, true) == JOIN_NOTHING);
    join_window_cancelled(&w, false);
    assert(!join_window_busy(&w));
}

static void timers_work_across_tick_counter_wraparound(void) {
    const uint32_t start = UINT32_MAX - 100;
    const uint32_t failure = start + 50;
    struct join_window w = {0};
    assert(join_window_begin(&w, start));
    assert(tick(&w, start, true) == JOIN_START_STEERING);
    join_window_failed(&w, failure);
    assert(tick(&w, failure + 3999, true) == JOIN_NOTHING);
    assert(tick(&w, failure + 4000, true) == JOIN_START_STEERING);
    assert(tick(&w, start + 59999, true) == JOIN_NOTHING);
    assert(tick(&w, start + 60000, true) == JOIN_CANCEL_STEERING);
    join_window_cancelled(&w, true);
    assert(!join_window_busy(&w));
}

int main(void) {
    retry_starts_four_seconds_after_failure();
    repeated_pulse_cannot_extend_the_window();
    startup_can_consume_the_window_without_starting_steering();
    expiry_requests_one_cancel_and_waits_for_the_sdk();
    cancellation_failure_does_not_end_steering();
    disable_cancels_during_steering_but_not_during_a_pause();
    success_can_beat_cancellation();
    timers_work_across_tick_counter_wraparound();
    puts("8 Zigbee pairing window scenarios passed.");
    return 0;
}
