#pragma once
#include <stdint.h>

/* Only the crash and fault handlers know their instruction addresses and replacements. */
int fault_word_allowed (uint32_t address, int writing, uint32_t value, uint32_t context);
int panic_word_allowed (uint32_t address, int writing, uint32_t value);
int display_register (uint32_t offset, int writing, uint32_t value);

#define LT_GPUINDADDR 0x0d800620
#define LT_GPUINDDATA 0x0d800624
#define GPU_REGISTER_SPACE 0xc0000000
#define LT_RSTCTRL 0x0d8005e0
#define RSTB_AI_I2S5 0x8
#define HW_RSTCTRL 0x0d800194
#define RSTB_AI_I2S3 0x4000
#define RSTB_CPU 0x210
#define CURRENT_THREAD 0x08173ba0
#define THREAD_PID 0x54
#define PID_MCP 1
