#ifndef PR_KEY_MATRIX_H
#define PR_KEY_MATRIX_H
#include <stdbool.h>
#include <stdint.h>
#define KEY_VALID_MASK UINT16_C(0x7fff)
#define KEY_DEBOUNCE_MS 20u
typedef struct {
    uint16_t raw, stable, tested, released;
    uint16_t presses, releases;
    uint32_t changed_at[16];
} key_matrix_t;
static inline void key_reset_coverage(key_matrix_t *m) {
    m->tested=0; m->released=0; m->presses=0; m->releases=0;
}
static inline void key_debounce(key_matrix_t *m, uint16_t raw, uint32_t now) {
    m->presses=0; m->releases=0;
    uint16_t changed=(uint16_t)(raw^m->raw);
    m->raw=raw;
    for (unsigned i=0;i<16u;++i) {
        uint16_t bit=(uint16_t)(1u<<i);
        if (changed&bit) m->changed_at[i]=now;
        if (((m->stable^raw)&bit) && (uint32_t)(now-m->changed_at[i])>=KEY_DEBOUNCE_MS) {
            m->stable^=bit;
            if (m->stable&bit) {
                m->presses|=bit;
                m->tested|=bit;
            } else {
                m->releases|=bit;
                m->released|=(uint16_t)(bit&m->tested);
            }
        }
    }
}
static inline unsigned key_passed(const key_matrix_t *m) {
    uint16_t x=(uint16_t)(m->tested&m->released&KEY_VALID_MASK);
    unsigned n=0;
    while(x) { n+=x&1u; x>>=1; }
    return n;
}
#endif
