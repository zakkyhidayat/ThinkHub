// ThinkHub (Qt 6 / Kirigami) — a read-only ThinkPad dashboard laid out like KDE System Settings.
//
// Environment:
//   THINKHUB_CLI=/path/to/thinkpad-dashboard   backend binary (default /usr/local/bin/thinkpad-dashboard)
//   THINKHUB_QT_CAPTURE_DIR=/abs/dir           render every page to PNG after the first reading, then exit
//   THINKHUB_QT_SAVE_REPORT=/abs/file.json     write the diagnostic report, print the result, then exit
//   THINKHUB_QT_READ_BIOS=1                    start the authorized BIOS read at launch (testing)

#include "backend.h"

#include <QApplication>
#include <cstdio>
#include <QDir>
#include <QIcon>
#include <QQmlApplicationEngine>
#include <QQuickWindow>
#include <QTimer>

namespace {

// Visual smoke check: step through the pages and grab the window.
void capture(QQuickWindow* window, const QString& directory, int page) {
    if (page >= window->property("pageCount").toInt()) {
        QCoreApplication::quit();
        return;
    }
    window->setProperty("currentIndex", page);
    QTimer::singleShot(600, window, [window, directory, page] {
        const QString file = QDir(directory).filePath(QStringLiteral("page-%1.png").arg(page + 1));
        if (!window->grabWindow().save(file)) {
            QCoreApplication::exit(1);
            return;
        }
        capture(window, directory, page + 1);
    });
}

}  // namespace

int main(int argc, char* argv[]) {
    // The same Qt Quick Controls style System Settings uses.
    if (qEnvironmentVariableIsEmpty("QT_QUICK_CONTROLS_STYLE")) {
        qputenv("QT_QUICK_CONTROLS_STYLE", "org.kde.desktop");
    }

    // QApplication (not QGuiApplication): the desktop style paints with the Breeze widget style.
    QApplication app(argc, argv);
    QApplication::setApplicationName(QStringLiteral("thinkhub-qt"));
    QApplication::setApplicationDisplayName(QStringLiteral("ThinkHub"));
    QApplication::setApplicationVersion(QString::fromLatin1(THINKHUB_VERSION));
    QApplication::setDesktopFileName(QStringLiteral("io.github.thinkhub.ThinkHub"));
    if (QIcon::themeName().isEmpty()) {
        QIcon::setThemeName(QStringLiteral("breeze"));
    }

    Backend backend;

    QQmlApplicationEngine engine;
    engine.setInitialProperties({{QStringLiteral("backend"), QVariant::fromValue(&backend)}});
    engine.loadFromModule("ThinkHub", "Main");
    if (engine.rootObjects().isEmpty()) {
        return 1;
    }

    QTimer poll;
    QObject::connect(&poll, &QTimer::timeout, &backend, &Backend::refresh);
    poll.start(5000);

    const QString captureDirectory = qEnvironmentVariable("THINKHUB_QT_CAPTURE_DIR");
    if (!captureDirectory.isEmpty()) {
        auto* window = qobject_cast<QQuickWindow*>(engine.rootObjects().constFirst());
        QDir().mkpath(captureDirectory);
        QObject::connect(&backend, &Backend::changed, window, [&backend, window, captureDirectory] {
            if (!backend.error().isEmpty()) {
                QCoreApplication::exit(1);
                return;
            }
            capture(window, captureDirectory, 0);
        }, Qt::SingleShotConnection);
    }
    // Headless check of the report path: write the report, print the outcome, then exit.
    const QString reportPath = qEnvironmentVariable("THINKHUB_QT_SAVE_REPORT");
    if (!reportPath.isEmpty()) {
        QObject::connect(&backend, &Backend::reportSaved, &app, [](const QString& error) {
            fprintf(stdout, "%s\n", error.isEmpty() ? "saved" : qPrintable(error));
            QCoreApplication::exit(error.isEmpty() ? 0 : 1);
        });
        backend.saveReport(reportPath);
    }
    // Headless check of the authorized BIOS read: start it at launch instead of pressing the button.
    if (!qEnvironmentVariableIsEmpty("THINKHUB_QT_READ_BIOS")) {
        backend.readBios();
    }
    backend.refresh();

    return app.exec();
}
