#include "touch_logic.h"
#include "display.h"

touch_result_t touch_decode_cst328(const uint8_t *frame, size_t length,
                                   touch_sample_t *sample) {
    if (!frame || !sample || length<7u) return TOUCH_BAD_FRAME;
    const uint8_t count=frame[5]&0x0Fu;
    if (count==0u) return TOUCH_NONE;
    if (count>5u || frame[6]!=0xABu) return TOUCH_BAD_FRAME;
    if ((frame[0]&0x0Fu)!=0x06u) return TOUCH_NONE;
    sample->x=(uint16_t)(((uint16_t)frame[1]<<4)|(frame[3]>>4));
    sample->y=(uint16_t)(((uint16_t)frame[2]<<4)|(frame[3]&0x0Fu));
    sample->count=count;
    sample->pressure=frame[4];
    return TOUCH_POINT;
}

touch_result_t touch_decode_cst3530(const uint8_t *frame, size_t length,
                                   touch_sample_t *sample) {
    if (!frame || !sample || length<4u) return TOUCH_BAD_FRAME;
    if (frame[2]!=0xFFu) return TOUCH_NONE;
    const unsigned contacts=frame[3]&15u;
    const unsigned keys=frame[3]>>4;
    // Empty poll data can occur between reports even during a held finger.
    // A release is explicit only when checksummed contact entries say so.
    if (!contacts) return TOUCH_NONE;
    // Reject malformed counts BEFORE calculating the checksum or offsets.
    if (contacts>5u || keys>4u || 5u*(keys+contacts)>length-4u)
        return TOUCH_BAD_FRAME;
    const unsigned payload=5u*(keys+contacts);
    uint16_t sum=0x55u;
    for (unsigned i=0;i<payload;++i) sum=(uint16_t)(sum+frame[4u+i]);
    const uint16_t expected=(uint16_t)(frame[0]|((uint16_t)frame[1]<<8));
    if (sum!=expected) return TOUCH_BAD_FRAME;

    touch_sample_t first={0};
    uint8_t active=0;
    for (unsigned i=0;i<contacts;++i) {
        const uint8_t *p=&frame[4u+5u*(keys+i)];
        // Event zero means no active contact. Ignore released points.
        if ((p[4]>>4)==0u) continue;
        if (!active) {
            first.x=(uint16_t)(p[0]|((uint16_t)(p[3]&15u)<<8));
            first.y=(uint16_t)(p[1]|((uint16_t)(p[3]>>4)<<8));
            first.pressure=p[2];
        }
        ++active;
    }
    if (!active) return TOUCH_RELEASE;
    first.count=active;
    *sample=first;
    return TOUCH_POINT;
}

bool touch_map(touch_sample_t raw, touch_transform_t transform,
               uint16_t *x, uint16_t *y) {
    unsigned u=transform.swap_xy?raw.y:raw.x;
    unsigned v=transform.swap_xy?raw.x:raw.y;
    if (!x || !y || u>LCD_WIDTH || v>LCD_HEIGHT) return false;
    if (u==LCD_WIDTH) --u;
    if (v==LCD_HEIGHT) --v;
    *x=(uint16_t)(transform.mirror_x?LCD_WIDTH-1u-u:u);
    *y=(uint16_t)(transform.mirror_y?LCD_HEIGHT-1u-v:v);
    return true;
}
