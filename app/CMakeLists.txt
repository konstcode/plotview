find_package(Qt6 6.5 REQUIRED COMPONENTS Widgets)
qt_standard_project_setup()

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

foreach(t plotview_app plotview)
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

