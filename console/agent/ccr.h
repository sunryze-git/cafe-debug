/* GamePad (DRC) pairing through IOS-PAD's /dev/ccr_cdc, the requests nn_ccr's CCRSysStartPairing,
 * CCRSysStopPairing and CCRSysGetPincode send, and nsysccr's CCRCDCGetWlanSettings. */
#pragma once
#include <stdint.h>

#define DRC_PAIR_REFUSED (-1004)
#define DRC_PAIR_SLOTS 2
#define DRC_PAIR_MAX_SECONDS 600
#define DRC_WLAN_SETTINGS_SIZE 113

typedef struct {
	/* Four digits from 0 to 3, as the TV shows them: spade, heart, diamond, club */
	uint32_t code;
	/* The DRH's */
	uint8_t mac[6];
} DrcPairCode;

/* Opens the DRH's WPS registrar for slot 0 or 1 (CCR_CDC_DESTINATION_DRC0 or DRC1) for 1 to
 * DRC_PAIR_MAX_SECONDS seconds. The PIN is code followed by 5678. code is written when the DRH's
 * MAC was read, even if the registrar did not start. Other arguments return DRC_PAIR_REFUSED. */
int drc_pair_start (uint32_t slot, uint32_t seconds, DrcPairCode *code);

int drc_pair_stop (void);

/* wps is the DRH's WPS status word, drcs the number of GamePads the DRH serves (1 or 2) */
int drc_pair_status (uint32_t *wps, uint32_t *drcs, DrcPairCode *code);

/* CCRCDCGetWlanSettings: the DRH's copy of slc:ccr.cdc.config.wlan_settings, which IOS-PAD sends it
 * on every attach. It holds the GamePad network's name and WPA2 key. */
int drc_wlan_settings (uint8_t *settings);
