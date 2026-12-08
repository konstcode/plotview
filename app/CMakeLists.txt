find_package(Qt6 6.5 REQUIRED COMPONENTS Widgets)
qt_standard_project_setup()

qt_add_executable(plotview WIN32 MACOSX_BUNDLE
    src/main.cpp
)

target_link_libraries(plotview PRIVATE Qt6::Widgets plotview_core)

if(MSVC)
    target_compile_options(plotview PRIVATE /W4 /permissive- /utf-8)
else()
    target_compile_options(plotview PRIVATE -Wall -Wextra -Wpedantic)
endif()

# Copy the Qt DLLs/plugins next to the exe so it runs straight from the build dir.
if(WIN32)
    get_target_property(_qmake Qt6::qmake IMPORTED_LOCATION)
    get_filename_component(_qt_bin "${_qmake}" DIRECTORY)
    add_custom_command(TARGET plotview POST_BUILD
        COMMAND "${_qt_bin}/windeployqt.exe" --no-translations --no-compiler-runtime
                --no-system-d3d-compiler --no-opengl-sw "$<TARGET_FILE:plotview>"
        COMMENT "windeployqt: copying Qt runtime next to plotview.exe"
        VERBATIM)
endif()
