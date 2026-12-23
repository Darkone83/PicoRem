#ifndef PR_BATTERY_H
#define PR_BATTERY_H
#include <stdbool.h>
#include <stdint.h>

/* r0.4: 100k/100k divider, GP29 ADC3, nominal 3.3 V ADC reference.
 * Calibrate against a meter on the as-built PCB before production.
 * Voltage-only estimate, never a charger safety limit or a fuel gauge. */
#ifndef PR_ADC_REF_MV
#define PR_ADC_REF_MV 3300u
#endif
#ifndef PR_VBAT_OFFSET_MV
#define PR_VBAT_OFFSET_MV 0
#endif
/* Selected conventional 1S 703450 pouch cell; capacity is nominal, not
 * measured charge. The voltage lookup remains a generic LiPo estimate. */
#define PR_CELL_NOMINAL_MV 3700u
#define PR_CELL_CAPACITY_MAH 1200u
#define PR_CELL_MODEL "703450"
#define PR_CAL_MIN_GAIN 900u
#define PR_CAL_MAX_GAIN 1100u
#define PR_CAL_MIN_METER_MV 3500u
#define PR_CAL_MAX_METER_MV 4200u
static inline bool battery_gain_valid(uint16_t gain) {
    return !gain||(gain>=PR_CAL_MIN_GAIN&&gain<=PR_CAL_MAX_GAIN);
}
#define PR_POWER_USB 1u
#define PR_POWER_CHRG 2u
#define PR_POWER_STDBY 4u
typedef struct {
    uint16_t raw, mv, gain_permille; /* 0 = nominal/un-calibrated */
    uint8_t pins, raw_pins, level;
    bool pins_valid, adc_ok, confirmed;
    bool usb_sof_active;
} battery_state_t;
typedef struct {
    uint8_t candidate, count;
    bool filter_valid;
    uint16_t filtered;
    bool sof_valid,sof_seen;
    uint16_t sof_frame;
    uint32_t sof_last_ms;
} battery_filter_t;

/* Interpolate conservative approximate single-cell voltage points.
 * Terminal voltage varies with current, temperature, chemistry and VREF. */
static inline uint8_t battery_level(unsigned mv) {
    static const uint16_t volts[]={3300,3500,3600,3700,3750,3800,3850,3900,4000,4100,4200};
    static const uint8_t pct[]={0,5,10,20,30,45,55,65,80,90,100};
    if(mv<=volts[0]) return 0;
    for(unsigned i=1;i<sizeof volts/sizeof volts[0];++i)
        if(mv<=volts[i])
            return (uint8_t)(pct[i-1]+((mv-volts[i-1])*(pct[i]-pct[i-1]))/(volts[i]-volts[i-1]));
    return 100;
}
static inline unsigned battery_mv(uint16_t raw) {
    int32_t mv=(int32_t)(((uint32_t)raw*PR_ADC_REF_MV*2u+2048u)/4096u)+PR_VBAT_OFFSET_MV;
    return mv<0?0u:(unsigned)mv;
}
static inline unsigned battery_mv_calibrated(uint16_t raw,uint16_t gain) {
    if(!battery_gain_valid(gain)||!gain)gain=1000u;
    return (battery_mv(raw)*gain+500u)/1000u;
}
static inline bool battery_meter_gain(uint16_t raw,unsigned meter_mv,uint16_t *gain) {
    if(!gain||raw>4095u||meter_mv<PR_CAL_MIN_METER_MV||meter_mv>PR_CAL_MAX_METER_MV)return false;
    unsigned nominal=battery_mv(raw);
    if(nominal<3000u||nominal>4700u)return false;
    unsigned calculated=(meter_mv*1000u+nominal/2u)/nominal;
    if(calculated<PR_CAL_MIN_GAIN||calculated>PR_CAL_MAX_GAIN)return false;
    *gain=(uint16_t)calculated;
    return true;
}
static inline bool battery_plausible(const battery_state_t *s) {
    unsigned raw_mv=battery_mv_calibrated(s->raw,s->gain_permille);
    return s->adc_ok && s->mv>=2800u && s->mv<=4350u && raw_mv>=2800u && raw_mv<=4350u;
}
static inline bool battery_estimate_valid(const battery_state_t *s) {
    return s->confirmed && battery_plausible(s);
}
/* USB data activity is independent of COM open/close. A stopped SOF
 * counter cannot prove physical unplug (a host can suspend), so use
 * isolated GP25 + the charger outputs for charge-only connections.
 * Do not claim USB power on an uncorroborated stuck/floating VBUS_N. */
typedef enum {PR_USB_CHECKING,PR_USB_BATTERY,PR_USB_HOST,PR_USB_CHARGER,PR_USB_UNVERIFIED} pr_usb_state_t;
static inline pr_usb_state_t battery_usb_state(const battery_state_t *s){
    if(s->usb_sof_active)return PR_USB_HOST;
    if(!s->pins_valid)return PR_USB_CHECKING;
    bool sense=(s->pins&PR_POWER_USB)!=0;
    unsigned charge=s->pins&(PR_POWER_CHRG|PR_POWER_STDBY);
    if(sense&&(charge==PR_POWER_CHRG||charge==PR_POWER_STDBY))return PR_USB_CHARGER;
    if(!sense&&!charge)return PR_USB_BATTERY;
    return PR_USB_UNVERIFIED;
}
/* Calibration requires a confirmed cell and no USB/charge indication.
 * Only use a real simultaneous meter reading; never assume full voltage. */
static inline bool battery_calibration_ready(const battery_state_t *s) {
    return s->confirmed&&s->adc_ok&&s->raw<=4095u&&s->raw_pins==0u&&battery_usb_state(s)==PR_USB_BATTERY;
}
static inline bool battery_usb_present(const battery_state_t *s){
    pr_usb_state_t mode=battery_usb_state(s);
    return mode==PR_USB_HOST||mode==PR_USB_CHARGER;
}
static inline uint8_t battery_effective_pins(const battery_state_t *s){
    return (uint8_t)((s->pins&~PR_POWER_USB)|(battery_usb_present(s)?PR_POWER_USB:0u));
}
static inline void battery_usb_sof(battery_state_t *s,battery_filter_t *f,uint16_t frame,uint32_t now){
    bool before=battery_usb_present(s);
    frame&=0x7ffu;
    if(f->sof_valid&&frame!=f->sof_frame){f->sof_seen=true;f->sof_last_ms=now;}
    f->sof_frame=frame;f->sof_valid=true;
    s->usb_sof_active=f->sof_seen&&(uint32_t)(now-f->sof_last_ms)<350u;
    if(before!=battery_usb_present(s))f->filter_valid=false;
}
static inline const char *battery_charge_text(const battery_state_t *s) {
    pr_usb_state_t mode=battery_usb_state(s);
    if(mode==PR_USB_CHECKING)return "Checking";
    if(mode==PR_USB_UNVERIFIED)return "VBUS unverified";
    if(mode==PR_USB_BATTERY)return s->confirmed&&battery_plausible(s)?"On battery":"No VBUS";
    if(!s->pins_valid)return "Checking";
    if(!s->confirmed) return "Cell unconfirmed";
    if(!battery_plausible(s)) return "Check voltage";
    unsigned status=s->pins&(PR_POWER_CHRG|PR_POWER_STDBY);
    if(status==PR_POWER_CHRG) return "Charging";
    if(status==PR_POWER_STDBY) return "Charge ended";
    if(status==0) return "Idle / unknown";
    return "Both low / check";
}
static inline void battery_pins(battery_state_t *s,battery_filter_t *f,uint8_t raw) {
    bool before=battery_usb_present(s);
    s->raw_pins=raw;
    if(f->candidate!=raw || !f->count) { f->candidate=raw; f->count=1; }
    else if(f->count<3) ++f->count;
    if(f->count>=3 && (!s->pins_valid || s->pins!=raw)) {
        if(!s->pins_valid || ((s->pins^raw)&PR_POWER_USB)) f->filter_valid=false;
        s->pins=raw; s->pins_valid=true;
        if(before!=battery_usb_present(s))f->filter_valid=false;
    }
}
static inline void battery_sample(battery_state_t *s,battery_filter_t *f,bool ok,uint16_t raw) {
    s->adc_ok=ok&&raw<=4095u;
    if(!s->adc_ok) { f->filter_valid=false; return; }
    s->raw=raw;
    unsigned mv=battery_mv_calibrated(raw,s->gain_permille);
    if(!f->filter_valid) { f->filtered=(uint16_t)mv; f->filter_valid=true; }
    else f->filtered=(uint16_t)((3u*f->filtered+mv+2u)/4u);
    s->mv=f->filtered;
    s->level=battery_level(s->mv);
}
#endif
