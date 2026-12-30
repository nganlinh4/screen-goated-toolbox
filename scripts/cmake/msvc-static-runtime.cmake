if(POLICY CMP0091)
    cmake_policy(SET CMP0091 NEW)
endif()

set(CMAKE_POLICY_DEFAULT_CMP0091 NEW CACHE STRING "" FORCE)
set(OPUS_STATIC_RUNTIME ON CACHE BOOL "" FORCE)
set(
    CMAKE_MSVC_RUNTIME_LIBRARY
    "MultiThreaded$<$<CONFIG:Debug>:Debug>"
    CACHE STRING "" FORCE
)

# Rust's path remapping does not cover __FILE__ in native dependencies.
# Keep project-relative file names in MSVC diagnostics and assertions.
file(TO_NATIVE_PATH "${CMAKE_SOURCE_DIR}" _sgt_native_source)
add_compile_options("$<$<AND:$<COMPILE_LANG_AND_ID:C,MSVC>,$<NOT:$<CONFIG:Debug>>>:/d1trimfile:${_sgt_native_source}>")
unset(_sgt_native_source)
