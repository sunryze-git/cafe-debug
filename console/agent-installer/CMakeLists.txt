cmake_minimum_required(VERSION 3.13)
project(agent-installer C)

set(CA_BUNDLE "" CACHE FILEPATH "PEM bundle of trusted root certificates")
set(RELEASE_API "https://api.github.com/repos/sunryze-git/cafe-debug/releases/latest" CACHE STRING
  "GitHub API URL of the release to install; a test build can point it at a local server")
if(NOT CA_BUNDLE OR NOT EXISTS "${CA_BUNDLE}")
  message(FATAL_ERROR "Set CA_BUNDLE to a PEM file of root certificates")
endif()

set(BIN2H "${CMAKE_CURRENT_SOURCE_DIR}/../agent/bin2h.cmake")
set(CA_HEADER "${CMAKE_CURRENT_BINARY_DIR}/ca_blob.h")
add_custom_command(
  OUTPUT "${CA_HEADER}"
  COMMAND "${CMAKE_COMMAND}" "-DINPUT=${CA_BUNDLE}" "-DOUTPUT=${CA_HEADER}" -DNAME=ca_blob -P "${BIN2H}"
  DEPENDS "${CA_BUNDLE}" "${BIN2H}"
  VERBATIM)

# The portlibs curl is static, so its dependencies come from pkg-config. Only the names are used:
# some devkitPro installs ship .pc files whose paths point at /opt/devkitpro, and the toolchain
# already searches the portlibs. The wiiu-env image's curl also needs Brotli without listing it.
find_package(PkgConfig REQUIRED)
pkg_check_modules(CURL REQUIRED libcurl)
find_path(CURL_HEADERS curl/curl.h REQUIRED)
find_library(BROTLIDEC NAMES libbrotlidec.a ONLY_CMAKE_FIND_ROOT_PATH NO_SYSTEM_ENVIRONMENT_PATH)
find_library(BROTLICOMMON NAMES libbrotlicommon.a ONLY_CMAKE_FIND_ROOT_PATH NO_SYSTEM_ENVIRONMENT_PATH)
set(CURL_LINK ${CURL_STATIC_LIBRARIES})
if(BROTLIDEC AND BROTLICOMMON)
  list(APPEND CURL_LINK "${BROTLIDEC}" "${BROTLICOMMON}")
endif()
add_executable(agent-installer main.c "${CA_HEADER}")
target_include_directories(agent-installer PRIVATE "${CMAKE_CURRENT_BINARY_DIR}" "${CURL_HEADERS}")
target_compile_definitions(agent-installer PRIVATE RELEASE_API="${RELEASE_API}")
target_compile_options(agent-installer PRIVATE -Wall -Wextra -Werror)
target_link_libraries(agent-installer PRIVATE ${CURL_LINK})
wut_create_rpx(agent-installer)
wut_create_wuhb(agent-installer NAME "Cafe Debug agent installer" AUTHOR "sunryze")
