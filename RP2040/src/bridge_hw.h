#ifndef PR_BRIDGE_HW_H
#define PR_BRIDGE_HW_H
#include "hardware/uart.h"
#include "pico/stdlib.h"
#include "bridge_baud.h"
#if defined(PICO_RP2040) && PICO_RP2040
#include "hardware/irq.h"
#include "hardware/sync.h"
#define PRB_RX_RING 8192u
#define PRB_TX_RING 2048u
static volatile uint16_t prb_rx_head,prb_rx_tail,prb_tx_head,prb_tx_tail;
static volatile uint8_t prb_rx_ring[PRB_RX_RING],prb_tx_ring[PRB_TX_RING];
static volatile uint32_t prb_rx_dropped,prb_uart_errors;
/* RX has priority over TX; no application work or blocking calls in IRQ. */
static void prb_uart_irq(void){
    while(uart_is_readable(uart0)){
        uint32_t v=uart_get_hw(uart0)->dr;
        if(v&0xf00u){++prb_uart_errors;continue;}
        uint16_t next=(uint16_t)((prb_rx_head+1u)&(PRB_RX_RING-1u));
        if(next==prb_rx_tail){++prb_rx_dropped;continue;}
        prb_rx_ring[prb_rx_head]=(uint8_t)v;prb_rx_head=next;
    }
    uart_get_hw(uart0)->rsr=0;
    while(prb_tx_tail!=prb_tx_head&&uart_is_writable(uart0)){
        uart_get_hw(uart0)->dr=prb_tx_ring[prb_tx_tail];
        prb_tx_tail=(uint16_t)((prb_tx_tail+1u)&(PRB_TX_RING-1u));
    }
    /* TX interrupts alone would spin with an empty software queue. */
    if(prb_tx_tail==prb_tx_head)uart_set_irq_enables(uart0,true,false);
}
static inline void prb_hw_rx_start(void){
    prb_rx_head=prb_rx_tail=prb_tx_head=prb_tx_tail=0;prb_rx_dropped=prb_uart_errors=0;
    irq_set_exclusive_handler(UART0_IRQ,prb_uart_irq);
    irq_set_priority(UART0_IRQ,0x40);
    irq_set_enabled(UART0_IRQ,true);uart_set_irq_enables(uart0,true,false);
}
static inline void prb_hw_rx_stop(void){
    uart_set_irq_enables(uart0,false,false);irq_set_enabled(UART0_IRQ,false);
    irq_remove_handler(UART0_IRQ,prb_uart_irq);
}
static inline bool prb_hw_read(uint8_t *b){
    if(prb_rx_tail==prb_rx_head)return false;
    *b=prb_rx_ring[prb_rx_tail];prb_rx_tail=(uint16_t)((prb_rx_tail+1u)&(PRB_RX_RING-1u));return true;
}
static inline void prb_hw_tx_service(prb_link_t *l,uint32_t now){
    /* Prepare outside the IRQ-disabled section. Head is published only
       after the bytes are fully written; ISR never reads unpublished data. */
    uint16_t head=prb_tx_head;
    for(unsigned i=0;i<PRB_BULK_FRAME;i++){
        uint16_t next=(uint16_t)((head+1u)&(PRB_TX_RING-1u));
        if(next==prb_tx_tail)break;
        uint8_t b;if(!prb_next_tx(l,now,&b))break;
        prb_tx_ring[head]=b;head=next;l->tx_bytes++;
    }
    if(head!=prb_tx_head){
        uint32_t irq=save_and_disable_interrupts();
        prb_tx_head=head;
        /* PL011 TX IRQ may require an initial FIFO write to become active. */
        prb_uart_irq();
        if(prb_tx_head!=prb_tx_tail)uart_set_irq_enables(uart0,true,true);
        restore_interrupts(irq);
    }
}
static inline void prb_hw_set_baud(uint32_t rate){
    uart_set_irq_enables(uart0,false,false);irq_set_enabled(UART0_IRQ,false);
    uart_set_baudrate(uart0,rate);prb_rx_head=prb_rx_tail=prb_tx_head=prb_tx_tail=0;
    while(uart_is_readable(uart0))(void)uart_getc(uart0);
    uart_get_hw(uart0)->rsr=0;
    irq_set_enabled(UART0_IRQ,true);uart_set_irq_enables(uart0,true,false);
}
#else
static inline void prb_hw_rx_start(void){}
static inline void prb_hw_rx_stop(void){}
static inline bool prb_hw_read(uint8_t *b){if(!uart_is_readable(uart0))return false;*b=(uint8_t)uart_getc(uart0);return true;}
static inline void prb_hw_set_baud(uint32_t rate){uart_set_baudrate(uart0,rate);}
static inline void prb_hw_tx_service(prb_link_t *l,uint32_t now){
    for(unsigned i=0;i<PRB_BULK_FRAME&&uart_is_writable(uart0);i++){
        uint8_t b;if(!prb_next_tx(l,now,&b))break;
        uart_putc_raw(uart0,(char)b);l->tx_bytes++;
    }
}
#endif
#define PRB_UART uart0
#define PRB_TX 0u
#define PRB_RX 1u
/* Reliability checkpoint: known base rate on both peers. Still discover
 * PRX capabilities (including bulk TCP), but do not switch UART speed.
 * The existing negotiator is retained; 0 enables 921600/460800 fallback
 * after the physical link is validated. No bridge firmware change. */
#ifndef PRB_HW_BAUD_LIMIT
#define PRB_HW_BAUD_LIMIT 2u
#endif
/* Keep the pins high impedance unless a powered module is explicitly linked. */
static bool prb_uart_active;
static uint32_t prb_shutdown_retries,prb_shutdown_unconfirmed;
/* Physical UART activation and its IRQ always run on the transport core. */
static inline void prb_hw_activate_uart(void){
    uart_init(PRB_UART,PRB_BAUD);
    uart_set_format(PRB_UART,8,1,UART_PARITY_NONE);
    uart_set_hw_flow(PRB_UART,false,false);
    gpio_set_function(PRB_TX,GPIO_FUNC_UART);
    gpio_set_function(PRB_RX,GPIO_FUNC_UART);
    gpio_disable_pulls(PRB_RX);
    for(unsigned i=0;i<64&&uart_is_readable(PRB_UART);i++)(void)uart_getc(PRB_UART);
    prb_hw_rx_start();prb_uart_active=true;
}
static inline void prb_hw_open(prb_link_t *l,uint32_t now){
    uint8_t seq=l->seq;
    memset(l,0,sizeof *l);l->seq=seq;l->baud=l->wire_baud=PRB_BAUD;l->baud_limit=PRB_HW_BAUD_LIMIT;l->enabled=true;
#if !defined(PICO_RP2040) || !PICO_RP2040
    prb_hw_activate_uart();
#endif
    (void)prb_request(l,PRB_HELLO,NULL,0,now);
    (void)prb_local_queue(l,PRB_POWER,PRB_ACTIVE,1);
}
static inline void prb_hw_close(prb_link_t *l){
    prb_hw_rx_stop();
    gpio_init(PRB_TX);gpio_set_dir(PRB_TX,GPIO_IN);gpio_disable_pulls(PRB_TX);
    gpio_init(PRB_RX);gpio_set_dir(PRB_RX,GPIO_IN);gpio_disable_pulls(PRB_RX);
    uart_deinit(PRB_UART);prb_uart_active=false;
    uint8_t seq=l->seq;
    memset(l,0,sizeof *l);l->seq=seq;
}
static inline bool prb_hw_service_ex(prb_link_t *l,uint32_t now,bool wanted,bool fast,bool pause){
    if(!l->enabled)return false;
    if(!prb_uart_active)prb_hw_activate_uart();
    bool changed=false;
    prb_hw_tx_service(l,now);
    uint8_t b;
    for(unsigned i=0;i<2u*PRB_BULK_FRAME&&prb_hw_read(&b);i++){
        l->rx_bytes++;changed|=prb_receive(l,b,now);
    }
#if defined(PICO_RP2040) && PICO_RP2040
    l->rx_overruns=prb_rx_dropped;l->uart_errors=prb_uart_errors;
#endif
    if(!prb_baud_busy(l))changed|=prb_expire(l,now);
    if(l->closing&&!l->pending){
        if(prb_shutdown_ok(l)){prb_hw_close(l);return true;}
        if(prb_shutdown_retry(l)){
            l->closing=false;l->close_retry_at=now+250u;++prb_shutdown_retries;
            return true;
        }
        ++prb_shutdown_unconfirmed;prb_hw_close(l);return true;
    }
    if(pause&&!prb_baud_busy(l))return changed;
    if(!wanted||l->close_requested){l->queued_op=0;l->close_requested=true;fast=false;}
    if(l->queued_op==PRB_POWER&&l->queued_value!=PRB_ACTIVE)fast=false;
    uint8_t phase=l->baud_phase;uint32_t baud=l->baud;
    if(prb_baud_tick(l,now,fast,prb_hw_set_baud))return changed||phase!=l->baud_phase||baud!=l->baud;
    if(l->close_requested){
        if(!l->pending){
            if(!l->online||l->sleeping){
                if(!l->sleeping)++prb_shutdown_unconfirmed;
                prb_hw_close(l);return true;
            }
            if(l->close_attempts&&!prb_due(now,l->close_retry_at))return changed;
            const uint8_t mode=(l->remote.caps&PRB_CAP_LIGHT_SLEEP)?PRB_LIGHT_SLEEP:PRB_STANDBY;
            if(prb_request(l,PRB_POWER,&mode,1,now)){l->closing=true;++l->close_attempts;}
        }
        return changed;
    }
    if(prb_local_service(l,now))return true;
    (void)prb_poll(l,now);
    return changed;
}
static inline bool prb_hw_service(prb_link_t *l,uint32_t now,bool wanted,bool fast){
    return prb_hw_service_ex(l,now,wanted,fast,false);
}
#endif
