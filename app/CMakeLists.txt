find_package(Qt6 6.5 REQUIRED COMPONENTS Widgets)
qt_standard_project_setup()

# Qt 6.8's FindWrapOpenGL links "-framework AGL" on macOS, but AGL is gone
# from current macOS SDKs ("ld: framework 'AGL' not found"). Nothing here
# uses AGL, so drop it from the imported target.
if(APPLE AND TARGET WrapOpenGL::WrapOpenGL)
    get_target_property(_gl_libs WrapOpenGL::WrapOpenGL INTERFACE_LINK_LIBRARIES)
    if(_gl_libs)
        list(FILTER _gl_libs EXCLUDE REGEX "AGL")
        set_target_properties(WrapOpenGL::WrapOpenGL PROPERTIES INTERFACE_LINK_LIBRARIES "${_gl_libs}")
    endif()
endif()

# Everything but main(), so the app smoke test can link the same code.
qt_add_library(plotview_app STATIC
    src/MainWindow.cpp src/MainWindow.h
    src/PlotCanvas.cpp src/PlotCanvas.h
    src/CoreJob.cpp src/CoreJob.h
    src/SendTask.cpp src/SendTask.h
)
target_include_directories(plotview_app PUBLIC src)
target_link_libraries(plotview_app PUBLIC Qt6::Widgets plotview_core)

qt_add_executable(plotview WIN32 MACOSX_BUNDLE src/main.cpp)
target_link_libraries(plotview PRIVATE plotview_app)

# Headless check of the real window: opens every sample, renders it to PNG,
# times big.plt, and sends + cancels through SendTask.
# The offscreen platform finds no fonts on Windows unless told where they are.
set(_smoke_fonts "")
if(WIN32)
    set(_smoke_fonts "QT_QPA_FONTDIR=$ENV{SystemRoot}/Fonts")
endif()
qt_add_executable(plotview_app_smoke tests/app_smoke.cpp)
target_link_libraries(plotview_app_smoke PRIVATE plotview_app)
add_test(NAME app_smoke
    COMMAND plotview_app_smoke ${PROJECT_SOURCE_DIR}/samples ${CMAKE_CURRENT_BINARY_DIR}/smoke)
set_tests_properties(app_smoke PROPERTIES ENVIRONMENT
    "QT_QPA_PLATFORM=offscreen;QT_PLUGIN_PATH=${QT6_INSTALL_PREFIX}/${QT6_INSTALL_PLUGINS};${_smoke_fonts}")

foreach(t plotview_app plotview plotview_app_smoke)
    if(MSVC)
        target_compile_options(${t} PRIVATE /W4 /permissive- /utf-8)
    else()
        target_compile_options(${t} PRIVATE -Wall -Wextra -Wpedantic)
    endif()
endforeach()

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

# Same check at 150% scaling, so the PNGs show HiDPI rendering.
add_test(NAME app_smoke_150
    COMMAND plotview_app_smoke ${PROJECT_SOURCE_DIR}/samples ${CMAKE_CURRENT_BINARY_DIR}/smoke-150)
set_tests_properties(app_smoke_150 PROPERTIES ENVIRONMENT
    "QT_QPA_PLATFORM=offscreen;QT_SCALE_FACTOR=1.5;QT_PLUGIN_PATH=${QT6_INSTALL_PREFIX}/${QT6_INSTALL_PLUGINS};${_smoke_fonts}")
