cmake_minimum_required(VERSION 3.25)
project(host_pipeline_bench LANGUAGES CXX)

# Path to amf/public/include from https://github.com/GPUOpen-LibrariesAndSDKs/AMF
set(AMF_INCLUDE_DIR "" CACHE PATH "AMF SDK headers (amf/public/include)")
if(NOT EXISTS "${AMF_INCLUDE_DIR}/core/Factory.h")
  message(FATAL_ERROR "Set -DAMF_INCLUDE_DIR=<AMF checkout>/amf/public/include")
endif()

add_executable(bench bench.cpp)
target_compile_features(bench PRIVATE cxx_std_20)
target_compile_options(bench PRIVATE /EHsc /W3 /permissive-)
target_include_directories(bench PRIVATE "${AMF_INCLUDE_DIR}")
target_link_libraries(bench PRIVATE d3d11 dxgi windowsapp user32)
