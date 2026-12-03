/*
 * DragonTrace NimBLE host — ESP32-C3 (field).
 * Requires CONFIG_BT_ENABLED + CONFIG_BT_NIMBLE_ENABLED.
 * Peer MAC addresses are never retained.
 */
#include <stdint.h>
#include <string.h>
#include <stdbool.h>

#include "esp_log.h"
#include "esp_bt.h"
#include "nimble/nimble_port.h"
#include "nimble/nimble_port_freertos.h"
#include "host/ble_hs.h"
#include "host/ble_gap.h"
#include "services/gap/ble_svc_gap.h"

static const char *TAG = "dt_nimble";
static bool g_started = false;
static uint8_t g_adv_data[31];
static uint8_t g_adv_len = 0;
static uint8_t g_own_addr_type = 0;

extern void dragontrace_on_scan_mfg(const uint8_t *data, uint16_t len, int8_t rssi);

static void copy_mfg_and_forward(const struct ble_gap_disc_desc *desc)
{
    if (desc == NULL || desc->data == NULL || desc->length_data == 0) {
        return;
    }
    const uint8_t *p = desc->data;
    uint8_t remaining = desc->length_data;
    while (remaining >= 2) {
        uint8_t field_len = p[0];
        if (field_len == 0 || field_len + 1 > remaining) {
            break;
        }
        uint8_t ad_type = p[1];
        if (ad_type == 0xFF && field_len >= 1) {
            const uint8_t *mfg = &p[2];
            uint16_t mfg_len = (uint16_t)(field_len - 1);
            dragontrace_on_scan_mfg(mfg, mfg_len, desc->rssi);
        }
        p += field_len + 1;
        remaining = (uint8_t)(remaining - (field_len + 1));
    }
}

static int gap_event_cb(struct ble_gap_event *event, void *arg)
{
    (void)arg;
    switch (event->type) {
    case BLE_GAP_EVENT_DISC:
        copy_mfg_and_forward(&event->disc);
        return 0;
    case BLE_GAP_EVENT_DISC_COMPLETE:
        ESP_LOGI(TAG, "disc complete reason=%d", event->disc_complete.reason);
        return 0;
    case BLE_GAP_EVENT_ADV_COMPLETE:
        ESP_LOGI(TAG, "adv complete reason=%d", event->adv_complete.reason);
        return 0;
    default:
        return 0;
    }
}

static void on_sync(void)
{
    int rc = ble_hs_id_infer_auto(0, &g_own_addr_type);
    if (rc != 0) {
        ESP_LOGE(TAG, "ble_hs_id_infer_auto rc=%d", rc);
    }
}

static void on_reset(int reason)
{
    ESP_LOGW(TAG, "nimble reset reason=%d", reason);
}

static void host_task(void *param)
{
    (void)param;
    nimble_port_run();
    nimble_port_freertos_deinit();
}

int dragontrace_nimble_host_init(void)
{
    if (g_started) {
        return 0;
    }
    esp_err_t err = nimble_port_init();
    if (err != ESP_OK) {
        ESP_LOGE(TAG, "nimble_port_init failed: %s", esp_err_to_name(err));
        return (int)err;
    }
    ble_hs_cfg.sync_cb = on_sync;
    ble_hs_cfg.reset_cb = on_reset;
    ble_svc_gap_device_name_set("DragonTrace");
    nimble_port_freertos_init(host_task);
    g_started = true;
    ESP_LOGI(TAG, "nimble host started (C3 duty-cycled)");
    return 0;
}

int dragontrace_nimble_set_adv_data(const uint8_t *data, uint16_t len)
{
    if (data == NULL || len == 0 || len > sizeof(g_adv_data)) {
        return -1;
    }
    if (len + 2 > sizeof(g_adv_data)) {
        return -2;
    }
    g_adv_data[0] = (uint8_t)(len + 1);
    g_adv_data[1] = 0xFF;
    memcpy(&g_adv_data[2], data, len);
    g_adv_len = (uint8_t)(len + 2);
    int rc = ble_gap_adv_set_data(g_adv_data, g_adv_len);
    if (rc != 0) {
        ESP_LOGE(TAG, "ble_gap_adv_set_data rc=%d", rc);
    }
    return rc;
}

int dragontrace_nimble_gap_adv_start(void)
{
    struct ble_gap_adv_params adv = {0};
    adv.conn_mode = BLE_GAP_CONN_MODE_NON;
    adv.disc_mode = BLE_GAP_DISC_MODE_GEN;
    adv.itvl_min = BLE_GAP_ADV_ITVL_MS(300);
    adv.itvl_max = BLE_GAP_ADV_ITVL_MS(300);
    int rc = ble_gap_adv_start(g_own_addr_type, NULL, BLE_HS_FOREVER, &adv, gap_event_cb, NULL);
    if (rc != 0 && rc != BLE_HS_EALREADY) {
        ESP_LOGE(TAG, "ble_gap_adv_start rc=%d", rc);
        return rc;
    }
    return 0;
}

int dragontrace_nimble_gap_adv_stop(void)
{
    int rc = ble_gap_adv_stop();
    if (rc != 0 && rc != BLE_HS_EALREADY) {
        return rc;
    }
    return 0;
}

int dragontrace_nimble_gap_disc(void)
{
    struct ble_gap_disc_params disc = {0};
    disc.passive = 1;
    disc.itvl = BLE_GAP_SCAN_ITVL_MS(150);
    disc.window = BLE_GAP_SCAN_WIN_MS(50);
    disc.filter_duplicates = 1;
    int rc = ble_gap_disc(g_own_addr_type, BLE_HS_FOREVER, &disc, gap_event_cb, NULL);
    if (rc != 0 && rc != BLE_HS_EALREADY) {
        ESP_LOGE(TAG, "ble_gap_disc rc=%d", rc);
        return rc;
    }
    return 0;
}

int dragontrace_nimble_gap_disc_cancel(void)
{
    int rc = ble_gap_disc_cancel();
    if (rc != 0 && rc != BLE_HS_EALREADY) {
        return rc;
    }
    return 0;
}

int dragontrace_nimble_register_scan_cb(void)
{
    return 0;
}
