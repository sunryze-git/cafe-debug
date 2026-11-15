cmake_minimum_required(VERSION 3.13)
project(vwii-launch C)

add_executable(vwii-launch main.c)
target_compile_options(vwii-launch PRIVATE -Wall -Wextra -Werror)
wut_create_rpx(vwii-launch)
wut_create_wuhb(vwii-launch NAME "vWii launch test" AUTHOR "sunryze")
