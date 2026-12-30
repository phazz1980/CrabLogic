#ifndef TR4_RECEIVER_H
#define TR4_RECEIVER_H
#include "manifest.h"
#define TR4_RX_HEADER_BYTES 48u
#define TR4_RX_CHUNK 2048u
typedef struct {uint64_t generation;uint8_t id[16];uint32_t revision;} tr4_transaction;
typedef enum { TR4_RECOVERY_READY=1, TR4_MAIN_WRITING=2 } tr4_write_phase;
typedef struct {
    /* All observations/permissions derived locally from the trusted durable
       journal and original trusted inventory, never from wire. */
    tr4_transaction tx;
    tr4_write_phase phase;
    tr4_policy policy;
} tr4_rx_snapshot;
typedef struct {
    /* read: positive partial length, 0 clean EOF, negative error; must be
       individually bounded. expired checks a fixed whole-transfer deadline. */
    int (*read)(void *ctx,uint8_t *out,size_t cap);
    bool (*expired)(void *ctx);
} tr4_rx_io;
typedef struct {
    /* load must independently check expected journal phase, confirmed
       recovery boot/slot, trusted keys and original base. The receiver
       rejects a mismatch with the wire transaction/revision. */
    bool (*load)(void *ctx,tr4_rx_snapshot *out);
    /* Commit durable MainWriting authorization before the erase, sufficient
       for retry of the SAME transaction. No authorization from host bytes. */
    bool (*authorize_write)(void *ctx,const tr4_transaction *tx,const tr4_plan *plan,tr4_transaction *confirmed);
    /* Storage adapter must independently refuse any partition but inactive
       ota_0 when running/boot==confirmed ota_1. */
    bool (*begin)(void *ctx,uint32_t bytes);
    bool (*write)(void *ctx,uint32_t offset,const uint8_t *bytes,size_t n);
    bool (*finish)(void *ctx); /* ESP SDK image format/validation */
    bool (*readback)(void *ctx,uint32_t offset,uint8_t *bytes,size_t n);
    void (*abort)(void *ctx); /* no selection, retain recoverable journal */
    /* Must commit/read back journal MainStaged and durable MainTrialIntent
       before selection. These callbacks are a contract, not authority. */
    bool (*record_staged)(void *ctx,const tr4_transaction *tx,const tr4_plan *plan,tr4_transaction *confirmed);
    bool (*permit_trial)(void *ctx,const tr4_transaction *tx,const tr4_plan *plan,tr4_transaction *confirmed);
    bool (*select_main)(void *ctx,const tr4_transaction *tx,const tr4_plan *plan);
} tr4_rx_backend;

typedef enum {
    TR4_RX_OK=0,TR4_RX_FRAME,TR4_RX_POLICY,TR4_RX_IO,TR4_RX_MEMORY,
    TR4_RX_VERIFY,TR4_RX_JOURNAL,TR4_RX_WRITE,TR4_RX_IMAGE,
    TR4_RX_READBACK,TR4_RX_SELECT
} tr4_rx_result;
tr4_rx_result tr4_receive(const tr4_rx_io *io,void *ioctx,const tr4_rx_backend *backend,void *backendctx);
#endif
