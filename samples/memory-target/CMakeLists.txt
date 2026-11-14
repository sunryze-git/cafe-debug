cmake_minimum_required(VERSION 3.13)
project(memory-target C CXX)

set(LIBMOCHA_DIR "" CACHE PATH "libmocha source checkout")

add_executable(memory-target main.c "${LIBMOCHA_DIR}/source/utils.cpp")
target_include_directories(memory-target PRIVATE "${LIBMOCHA_DIR}/include" "${LIBMOCHA_DIR}/source")
target_link_libraries(memory-target PRIVATE stdc++)

wut_create_rpx(memory-target)
wut_create_wuhb(memory-target NAME "Toolkit memory target" AUTHOR "sunryze")
