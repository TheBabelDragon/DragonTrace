/*
 * DragonTrace NimBLE FFI surface.
 * Linked on ESP-IDF target builds. Peer MAC addresses are never retained.
 */
#include <stdint.h>
#include <string.h>

__attribute__((weak)) int dragontrace_nimble_host_init(void) { return -1; }
__attribute__((weak)) int dragontrace_nimble_gap_adv_start(void) { return -1; }
__attribute__((weak)) int dragontrace_nimble_gap_adv_stop(void) { return 0; }
__attribute__((weak)) int dragontrace_nimble_gap_disc(void) { return -1; }
__attribute__((weak)) int dragontrace_nimble_gap_disc_cancel(void) { return 0; }
__attribute__((weak)) int dragontrace_nimble_set_adv_data(const uint8_t *data, uint16_t len) {
    (void)data;
    (void)len;
    return -1;
}
__attribute__((weak)) int dragontrace_nimble_register_scan_cb(void) { return -1; }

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
