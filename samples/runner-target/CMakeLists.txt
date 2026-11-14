cmake_minimum_required(VERSION 3.13)
project(runner-target C)

add_executable(runner-target main.c)
target_compile_options(runner-target PRIVATE -Wall -Wextra -Werror)
wut_create_rpx(runner-target)
wut_create_wuhb(runner-target NAME "Toolkit run target" AUTHOR "sunryze")
