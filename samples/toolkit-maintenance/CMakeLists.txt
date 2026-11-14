cmake_minimum_required(VERSION 3.13)
project(toolkit-maintenance C CXX)

set(LIBMOCHA_DIR "" CACHE PATH "libmocha source checkout")
set(MODULE_FILE "" CACHE FILEPATH "RPX embedded by the install mode")
set(TOOLKIT_INSTALL_BUILD_ID "" CACHE STRING "Agent build installed by this package")
if(NOT MODULE_FILE OR NOT EXISTS "${MODULE_FILE}")
  message(FATAL_ERROR "Set MODULE_FILE to the RPX that install mode should deploy")
endif()
get_filename_component(MODULE_NAME "${MODULE_FILE}" NAME)
if(NOT MODULE_NAME STREQUAL "00_mocha.rpx")
  message(FATAL_ERROR "MODULE_FILE must be the toolkit's 00_mocha.rpx setup module")
endif()

set(BIN2H "${CMAKE_CURRENT_SOURCE_DIR}/../../agent/bin2h.cmake")
set(MODULE_HEADER "${CMAKE_CURRENT_BINARY_DIR}/module_blob.h")
add_custom_command(
  OUTPUT "${MODULE_HEADER}"
  COMMAND "${CMAKE_COMMAND}" "-DINPUT=${MODULE_FILE}" "-DOUTPUT=${MODULE_HEADER}" -DNAME=module_blob -P "${BIN2H}"
  DEPENDS "${MODULE_FILE}" "${BIN2H}"
  VERBATIM)

function(add_maintenance target install_default display_name)
  add_executable(${target} main.cpp "${MODULE_HEADER}" "${LIBMOCHA_DIR}/source/utils.cpp")
  target_include_directories(${target} PRIVATE
    "${LIBMOCHA_DIR}/include"
    "${LIBMOCHA_DIR}/source"
    "${CMAKE_CURRENT_BINARY_DIR}")
  target_compile_definitions(${target} PRIVATE TOOLKIT_DEFAULT_INSTALL=${install_default}
    TOOLKIT_INSTALL_BUILD_ID="${TOOLKIT_INSTALL_BUILD_ID}")
  target_compile_options(${target} PRIVATE -Wall -Wextra -Werror)
  target_link_libraries(${target} PRIVATE stdc++)
  wut_create_rpx(${target})
  wut_create_wuhb(${target} NAME "${display_name}" AUTHOR "sunryze")
endfunction()

add_maintenance(toolkit-maintenance 0 "Toolkit LED test")
add_maintenance(toolkit-install 1 "Toolkit module installer")
