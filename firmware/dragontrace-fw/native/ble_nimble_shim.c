/*
 * DragonTrace NimBLE FFI wrappers.
 * Strong implementations must be provided by the board (nimble_host.c).
 * This translation unit does not supply weak fallbacks for production symbols.
 */
#include <stdint.h>

extern int dragontrace_nimble_host_init(void);
extern int dragontrace_nimble_gap_adv_start(void);
extern int dragontrace_nimble_gap_adv_stop(void);
extern int dragontrace_nimble_gap_disc(void);
extern int dragontrace_nimble_gap_disc_cancel(void);
extern int dragontrace_nimble_set_adv_data(const uint8_t *data, uint16_t len);
extern int dragontrace_nimble_register_scan_cb(void);

int dragontrace_ble_stack_init(void) {
    return dragontrace_nimble_host_init();
}
int dragontrace_ble_register_scan_cb(void) {
    return dragontrace_nimble_register_scan_cb();
}
int dragontrace_ble_set_adv_data(const uint8_t *data, uint16_t len) {
    return dragontrace_nimble_set_adv_data(data, len);
}
int ble_gap_adv_start_shim(void) { return dragontrace_nimble_gap_adv_start(); }
int ble_gap_adv_stop_shim(void) { return dragontrace_nimble_gap_adv_stop(); }
int ble_gap_disc_shim(void) { return dragontrace_nimble_gap_disc(); }
int ble_gap_disc_cancel_shim(void) { return dragontrace_nimble_gap_disc_cancel(); }
