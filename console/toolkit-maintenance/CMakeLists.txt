cmake_minimum_required(VERSION 3.13)
project(toolkit-maintenance C CXX)

set(LIBMOCHA_DIR "" CACHE PATH "libmocha source checkout")
set(MODULE_FILE "" CACHE FILEPATH "IPX embedded by the install mode")
set(TOOLKIT_INSTALL_BUILD_ID "" CACHE STRING "Agent build installed by this package")
if(NOT MODULE_FILE OR NOT EXISTS "${MODULE_FILE}")
  message(FATAL_ERROR "Set MODULE_FILE to the IPX that install mode should deploy")
endif()
get_filename_component(MODULE_NAME "${MODULE_FILE}" NAME)
if(NOT MODULE_NAME STREQUAL "9cafe.ipx")
  message(FATAL_ERROR "MODULE_FILE must be the toolkit's 9cafe.ipx Stroopwafel plugin")
endif()

set(BIN2H "${CMAKE_CURRENT_SOURCE_DIR}/../agent/bin2h.cmake")
set(MODULE_HEADER "${CMAKE_CURRENT_BINARY_DIR}/module_blob.h")
add_custom_command(
  OUTPUT "${MODULE_HEADER}"
  COMMAND "${CMAKE_COMMAND}" "-DINPUT=${MODULE_FILE}" "-DOUTPUT=${MODULE_HEADER}" -DNAME=module_blob -P "${BIN2H}"
  DEPENDS "${MODULE_FILE}" "${BIN2H}"
  VERBATIM)

find_path(MBEDTLS_HEADERS mbedtls/sha256.h REQUIRED)
find_library(MBEDCRYPTO NAMES libmbedcrypto.a REQUIRED)
add_executable(toolkit-install install.c "${MODULE_HEADER}")
target_include_directories(toolkit-install PRIVATE "${MBEDTLS_HEADERS}" "${CMAKE_CURRENT_BINARY_DIR}")
target_compile_definitions(toolkit-install PRIVATE TOOLKIT_INSTALL_BUILD_ID="${TOOLKIT_INSTALL_BUILD_ID}")
target_compile_options(toolkit-install PRIVATE -Wall -Wextra -Werror)
target_link_libraries(toolkit-install PRIVATE "${MBEDCRYPTO}")
wut_create_rpx(toolkit-install)
wut_create_wuhb(toolkit-install NAME "Cafe Debug agent installer" AUTHOR "sunryze")

# Only the standalone LED diagnostic uses stock Mocha's BSP interface.
if(LIBMOCHA_DIR)
  add_executable(toolkit-maintenance main.cpp "${LIBMOCHA_DIR}/source/utils.cpp")
  target_include_directories(toolkit-maintenance PRIVATE "${LIBMOCHA_DIR}/include" "${LIBMOCHA_DIR}/source")
  target_compile_options(toolkit-maintenance PRIVATE -Wall -Wextra -Werror)
  target_link_libraries(toolkit-maintenance PRIVATE stdc++)
  wut_create_rpx(toolkit-maintenance)
  wut_create_wuhb(toolkit-maintenance NAME "Toolkit LED test" AUTHOR "sunryze")
endif()
