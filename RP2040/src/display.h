#ifndef DISPLAY_H
#define DISPLAY_H
#include <stdint.h>
#include <stdbool.h>
#define LCD_WIDTH 240u
#define LCD_HEIGHT 320u
void display_init(void);
/* Relative to the calibrated original portrait orientation. */
void display_set_rotated(bool rotated);
void display_service(void);
void display_set_wait_hook(void (*hook)(void));
void display_flush(void);
bool display_busy(void);
bool display_take_fault(void);
void display_fill(unsigned x, unsigned y, unsigned w, unsigned h, uint16_t rgb);
void display_pixels(unsigned x, unsigned y, unsigned w, unsigned h, const uint16_t *pixels);
void display_pattern(void);
void display_backlight(bool on);
void display_brightness(unsigned percent);
void display_sleep(bool asleep);
void display_touch_reset(void);
void display_clock_changed(void);
unsigned display_bus_hz(void);
void display_use_safe_bus(bool safe);
bool display_safe_bus(void);
#endif
