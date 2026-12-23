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
touch_result_t touch_read(touch_sample_t *sample);
uint32_t touch_irq_count(void);
void touch_clock_changed(void);
unsigned touch_bus_hz(void);
#endif
