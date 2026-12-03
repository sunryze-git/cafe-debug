/* Fixed views of IOS-BSP attributes, and the few writes the PC may ask for. */
#pragma once
#include <stdint.h>

#define BSP_READ_MAX 148
#define BSP_READ_REFUSED (-1002)
#define BSP_WRITE_REFUSED (-1004)

typedef enum {
	BSP_BOARD_REVISION = 1,
	BSP_ASIC_REVISION = 2,
	BSP_DEVICE_PRESENCE = 3,
	BSP_POWER_MODE = 4,
	BSP_IOP_CLOCK = 5,
	BSP_CPU_UTILIZATION = 6,
	BSP_SMC_REVISION = 7,
	BSP_NOTIFICATION_LED = 8,
	BSP_RTC_REVISION = 9,
	BSP_RTC_COUNTER = 10,
	BSP_RTC_LOW_BATTERY = 11,
	BSP_PPC_SUMMARY = 12,
	BSP_PPC_CORE0 = 13,
	BSP_PPC_CORE1 = 14,
	BSP_PPC_CORE2 = 15,
	BSP_OS_VERSION = 16,
	BSP_CLOCK_INFO = 17,
	BSP_FAN_SPEED_MODE = 18,
	BSP_FAN_POWER = 19,
	BSP_POWER_FAILURE_STATE = 20,
	BSP_RTC_SRAM = 21,
	BSP_SYSTEM_ERROR = 22,
	BSP_DRH_RESET_SUPPORT = 23,
	BSP_WAKE_TIMER = 24,
	BSP_WAKE_TIMER_ENABLED = 25,
	BSP_WOKE_BY_TIMER = 26,
	BSP_OFF_TIMER = 27,
	BSP_OFF_TIMER_ENABLED = 28,
	BSP_DDR_COUNTERS = 29,
} BspAttribute;

/* out has BSP_READ_MAX bytes. length is written only on success. */
int bsp_read (uint32_t id, uint8_t *out, uint32_t *length);

/* SMC SystemEventFlag bits, as MCP's event poller (0x05028508) logs them */
#define SMC_EVENT_POWER_BUTTON 0x40
#define SMC_EVENT_EJECT_BUTTON 0x20

/* Reads SMC SystemEventFlag, which MCP also reads when the SMC signals an event. A read appears to
 * clear the events, so only the crash screen reads it, once Cafe OS is gone. */
int bsp_read_system_events (uint8_t *flags);

/* CCRH Reset modes */
#define BSP_DRH_RELEASE 1
#define BSP_DRH_HOLD 3
#define BSP_DRH_RESET 4

/* Writes CCRH Reset, the DRH's hardware reset line. Other modes return BSP_WRITE_REFUSED. */
int bsp_reset_drh (uint32_t mode);

/* Writes GPIO FanSpeed, a binary fan control whose fast and slow values are not established. It stays
 * set until the next write or restart. Values other than 0 and 1 return BSP_WRITE_REFUSED. */
int bsp_set_fan_mode (uint32_t mode);
