#ifndef PR_TOUCH_H
#define PR_TOUCH_H
#include "touch_logic.h"
#define PR_TOUCH_ADDR 0x58u
// Call before display_init so a shared reset connection cannot reset an
// initialized LCD. GP18 is never actively driven high.
void touch_hw_prepare(void);
bool touch_probe(void);
/* Core 0 owns I2C0. Start and service never wait for bus bytes. */
bool touch_poll_start(void);
bool touch_poll_service(touch_sample_t *sample,touch_result_t *result);
bool touch_poll_busy(void);
void touch_poll_cancel(void);
/* Mask the touch IRQ and discard any in-flight report when offline. */
void touch_quarantine(void);
/* Reset-held deep sleep. Prepare separately before restoring a shared LCD;
 * probe after the final display reset/release. Combined resume is available
 * for isolated touch-driver tests. */
void touch_suspend(void);
bool touch_resume(void);
/* Bounded INFO/report/ACK retry at 100 kHz, without resetting the panel. */
bool touch_recover_safe(void);
const char *touch_check_text(void);
uint32_t touch_irq_count(void);
void touch_clock_changed(void);
unsigned touch_bus_hz(void);
#endif
