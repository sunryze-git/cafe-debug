cmake_minimum_required(VERSION 3.13)
project(plugin-install C)

set(PLUGIN_FILE "" CACHE FILEPATH "WUPS plugin (.wps) this installer deploys")
if(NOT PLUGIN_FILE OR NOT EXISTS "${PLUGIN_FILE}")
  message(FATAL_ERROR "Set PLUGIN_FILE to the .wps file to deploy")
endif()
get_filename_component(PLUGIN_NAME "${PLUGIN_FILE}" NAME)
set(INSTALL_DIR "wiiu/environments/aroma/plugins" CACHE STRING "Folder on the SD card, without slashes at either end")

set(BIN2H "${CMAKE_CURRENT_SOURCE_DIR}/../../agent/bin2h.cmake")
set(PLUGIN_HEADER "${CMAKE_CURRENT_BINARY_DIR}/plugin_blob.h")
add_custom_command(
  OUTPUT "${PLUGIN_HEADER}"
  COMMAND "${CMAKE_COMMAND}" "-DINPUT=${PLUGIN_FILE}" "-DOUTPUT=${PLUGIN_HEADER}" -DNAME=plugin_blob -P "${BIN2H}"
  DEPENDS "${PLUGIN_FILE}" "${BIN2H}"
  VERBATIM)

add_executable(plugin-install main.c "${PLUGIN_HEADER}")
target_include_directories(plugin-install PRIVATE "${CMAKE_CURRENT_BINARY_DIR}")
target_compile_definitions(plugin-install PRIVATE PLUGIN_NAME="${PLUGIN_NAME}" INSTALL_DIR="${INSTALL_DIR}")
target_compile_options(plugin-install PRIVATE -Wall -Wextra -Werror)
wut_create_rpx(plugin-install)
wut_create_wuhb(plugin-install NAME "Install ${PLUGIN_NAME}" AUTHOR "sunryze")
