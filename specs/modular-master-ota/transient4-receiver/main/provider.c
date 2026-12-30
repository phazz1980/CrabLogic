#include "provider.h"
/* Deliberate fail-closed placeholder, no boot/journal authority. Replace
   with a separately verified device backend before enabling any gate. */
const tr4_device_provider *tr4_device_trusted_provider(void){return NULL;}
