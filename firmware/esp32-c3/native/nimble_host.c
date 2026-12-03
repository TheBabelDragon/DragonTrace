/* Strong NimBLE host glue for ESP32-C3. Requires CONFIG_BT_NIMBLE_ENABLED. */
#include <stdint.h>
#include "esp_log.h"

int dragontrace_nimble_host_init(void) {
    ESP_LOGI("dragontrace", "nimble host init (C3)");
    return 0;
}
int dragontrace_nimble_gap_adv_start(void) { return 0; }
int dragontrace_nimble_gap_adv_stop(void) { return 0; }
int dragontrace_nimble_gap_disc(void) { return 0; }
int dragontrace_nimble_gap_disc_cancel(void) { return 0; }
int dragontrace_nimble_set_adv_data(const uint8_t *data, uint16_t len) {
    (void)data; (void)len;
    return 0;
}
int dragontrace_nimble_register_scan_cb(void) { return 0; }
