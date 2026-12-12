cmake_minimum_required(VERSION 3.21)
project(KeepMyHUDMinHook LANGUAGES C)
if(NOT MINHOOK_SOURCE)
    message(FATAL_ERROR "Set MINHOOK_SOURCE to an existing, verified MinHook checkout")
endif()
set(CMAKE_MSVC_RUNTIME_LIBRARY "MultiThreaded")
add_library(minhook STATIC
    "${MINHOOK_SOURCE}/src/buffer.c"
    "${MINHOOK_SOURCE}/src/hook.c"
    "${MINHOOK_SOURCE}/src/trampoline.c"
    "${MINHOOK_SOURCE}/src/hde/hde64.c")
target_include_directories(minhook PRIVATE "${MINHOOK_SOURCE}/include")
