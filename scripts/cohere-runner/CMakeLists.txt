cmake_minimum_required(VERSION 3.20)
project(lott_cohere LANGUAGES C CXX)

set(LOTT_TRANSCRIBE_SOURCE "" CACHE PATH "Pinned transcribe.cpp source directory")
set(TRANSCRIBE_BUILD_SHARED OFF CACHE BOOL "" FORCE)
set(TRANSCRIBE_GGML_BACKEND_DL OFF CACHE BOOL "" FORCE)
set(TRANSCRIBE_BUILD_TESTS OFF CACHE BOOL "" FORCE)
set(TRANSCRIBE_BUILD_EXAMPLES OFF CACHE BOOL "" FORCE)
set(TRANSCRIBE_USE_OPENMP OFF CACHE BOOL "" FORCE)
set(GGML_NATIVE OFF CACHE BOOL "" FORCE)
add_subdirectory("${LOTT_TRANSCRIBE_SOURCE}" transcribe)
target_include_directories(transcribe PUBLIC "${LOTT_TRANSCRIBE_SOURCE}/include")

# The pinned runtime already detects CJK script when joining auto transcripts,
# but its timestamp alignment groups Japanese and Chinese as a single word.
# Use the same script check for alignment without changing recognition or text.
set(cohere_dir "${LOTT_TRANSCRIBE_SOURCE}/src/arch/cohere_v2")
set(upstream_model "${cohere_dir}/model.cpp")
set(alignment_call "m->text.map_to_ctc_labels(pr.text, rc.language, words, label_error);")
set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS "${upstream_model}")
file(READ "${upstream_model}" cohere_model)
string(FIND "${cohere_model}" "${alignment_call}" alignment_offset)
if(alignment_offset EQUAL -1)
    message(FATAL_ERROR "Review the Cohere automatic CJK alignment patch for this transcribe.cpp revision")
endif()
string(REPLACE "${alignment_call}" [=[
const std::string alignment_language =
        rc.language == "auto" && is_chinese_or_japanese_script(pr.text) ? "ja" : rc.language;
    m->text.map_to_ctc_labels(pr.text, alignment_language, words, label_error);
]=] cohere_model "${cohere_model}")
set(aligned_model "${CMAKE_CURRENT_BINARY_DIR}/cohere-model.cpp")
file(CONFIGURE OUTPUT "${aligned_model}" CONTENT "${cohere_model}" @ONLY)
set_source_files_properties("${upstream_model}" TARGET_DIRECTORY transcribe PROPERTIES HEADER_FILE_ONLY TRUE)
set_source_files_properties("${aligned_model}" TARGET_DIRECTORY transcribe PROPERTIES INCLUDE_DIRECTORIES "${cohere_dir}")
target_sources(transcribe PRIVATE "${aligned_model}")

add_executable(lott-cohere main.cpp)
target_compile_features(lott-cohere PRIVATE cxx_std_17)
target_link_libraries(lott-cohere PRIVATE transcribe)
set_target_properties(lott-cohere PROPERTIES RUNTIME_OUTPUT_DIRECTORY "${CMAKE_BINARY_DIR}/bin")
