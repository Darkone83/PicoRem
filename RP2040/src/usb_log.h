#ifndef PR_USB_LOG_H
#define PR_USB_LOG_H
/* Text logging is deliberately mutually exclusive with Studio binary mode. */
#include <stdio.h>
#include <stdarg.h>
#include <stdbool.h>
extern bool pr_usb_text_mode;
static inline int pr_log_printf(const char *fmt, ...) {
    if(!pr_usb_text_mode)return 0;
    va_list ap;va_start(ap,fmt);int n=vprintf(fmt,ap);va_end(ap);return n;
}
static inline int pr_log_puts(const char *s) { return pr_usb_text_mode?puts(s):0; }
#define printf pr_log_printf
#define puts pr_log_puts
#endif
