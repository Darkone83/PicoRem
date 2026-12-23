#ifndef PR_TOUCH_H
#define PR_TOUCH_H
#include "touch_logic.h"
#define PR_TOUCH_ADDR 0x58u
// Call before display_init so a shared reset connection cannot reset an
// initialized LCD. GP18 is never actively driven high.
void touch_hw_prepare(void);
bool touch_probe(void);
void touch_scan(void);
void touch_bus_report(void);
/* Core 0 owns I2C0. Start and service never wait for bus bytes. */
bool touch_poll_start(void);
bool touch_poll_service(touch_sample_t *sample,touch_result_t *result);
bool touch_poll_busy(void);
void touch_poll_cancel(void);
/* Reset-held deep sleep; resume preserves the last validated bus speed. */
void touch_suspend(void);
void touch_resume(void);
uint32_t touch_irq_count(void);
void touch_clock_changed(void);
unsigned touch_bus_hz(void);
#endif
