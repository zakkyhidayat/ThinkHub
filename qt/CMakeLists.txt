cmake_minimum_required(VERSION 3.21)

project(ThinkHubQt VERSION 0.6.2 LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)
# Distro packages find Qt and Kirigami through the system linker paths. Without this,
# Qt's rpath feature adds an empty RUNPATH, which Fedora's rpmbuild rejects.
set(CMAKE_SKIP_RPATH ON)

# Default backend path compiled into the app. Packages set /usr/bin; developer builds keep /usr/local/bin.
set(THINKHUB_CLI_PATH "/usr/local/bin/thinkpad-dashboard" CACHE FILEPATH "Installed backend CLI")

find_package(Qt6 6.5 REQUIRED COMPONENTS Widgets Qml Quick)

qt_standard_project_setup()
if(COMMAND qt_policy AND Qt6_VERSION VERSION_GREATER_EQUAL 6.8)
    qt_policy(SET QTP0004 NEW)
endif()

qt_add_executable(thinkhub-qt
    src/main.cpp
    src/backend.h
    src/backend.cpp
)

qt_add_qml_module(thinkhub-qt
    URI ThinkHub
    VERSION 1.0
    RESOURCE_PREFIX /qt/qml
    QML_FILES
        qml/Main.qml
        qml/PageButton.qml
        qml/pages.js
    NO_CACHEGEN
    NO_IMPORT_SCAN
)

target_include_directories(thinkhub-qt PRIVATE src)
target_compile_definitions(thinkhub-qt PRIVATE THINKHUB_VERSION="${PROJECT_VERSION}" THINKHUB_DEFAULT_CLI="${THINKHUB_CLI_PATH}")
target_link_libraries(thinkhub-qt PRIVATE Qt6::Widgets Qt6::Qml Qt6::Quick)

if(CMAKE_CXX_COMPILER_ID MATCHES "GNU|Clang")
    target_compile_options(thinkhub-qt PRIVATE -Wall -Wextra)
endif()

install(TARGETS thinkhub-qt RUNTIME DESTINATION bin)
install(FILES io.github.thinkhub.ThinkHub.desktop DESTINATION share/applications)
install(FILES ../data/icons/io.github.thinkhub.ThinkHub.svg
        DESTINATION share/icons/hicolor/scalable/apps)
