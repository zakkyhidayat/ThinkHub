#include "backend.h"

#include <QJsonDocument>
#include <QFileDevice>
#include <QJsonObject>
#include <QSaveFile>
#include <QTimer>
#include <QUrl>
#include <QVariant>

namespace {
constexpr int kReadTimeoutMs = 45'000;
#ifndef THINKHUB_DEFAULT_CLI
#define THINKHUB_DEFAULT_CLI "/usr/local/bin/thinkpad-dashboard"
#endif
constexpr char kDefaultCli[] = THINKHUB_DEFAULT_CLI;
}  // namespace

Backend::Backend(QObject* parent) : QObject(parent) {}

QString Backend::cliPath() {
    const QString path = qEnvironmentVariable("THINKHUB_CLI");
    return path.isEmpty() ? QString::fromLatin1(kDefaultCli) : path;
}

void Backend::fail(const QString& message) {
    m_error = message;
    emit changed();
}

void Backend::refresh() {
    if (m_process) {
        return;
    }

    auto* process = new QProcess(this);
    m_process = process;
    process->setProgram(cliPath());
    process->setArguments({QStringLiteral("status")});
    process->setStandardInputFile(QProcess::nullDevice());

    connect(process, &QProcess::errorOccurred, this, [this, process](QProcess::ProcessError error) {
        if (error != QProcess::FailedToStart) {
            return;  // Crashes and timeouts are reported by finished().
        }
        const QString message =
            QStringLiteral("Backend not found at %1: %2").arg(cliPath(), process->errorString());
        process->deleteLater();
        m_process = nullptr;
        fail(message);
    });

    connect(process, &QProcess::finished, this,
            [this, process](int exitCode, QProcess::ExitStatus status) {
                const QByteArray out = process->readAllStandardOutput();
                const QString err = QString::fromUtf8(process->readAllStandardError()).trimmed();
                process->deleteLater();
                m_process = nullptr;

                if (status != QProcess::NormalExit || exitCode != 0) {
                    fail(err.isEmpty() ? QStringLiteral("Backend exited with code %1").arg(exitCode) : err);
                    return;
                }
                QJsonParseError parseError;
                const QJsonDocument doc = QJsonDocument::fromJson(out, &parseError);
                if (parseError.error != QJsonParseError::NoError || !doc.isObject()) {
                    fail(QStringLiteral("Backend returned invalid JSON: %1").arg(parseError.errorString()));
                    return;
                }
                m_status = doc.object().toVariantMap();
                m_error.clear();
                notifyBattery(m_status);
                emit changed();
            });

    // A hung backend must not freeze the poll loop forever.
    QTimer::singleShot(kReadTimeoutMs, process, [process] {
        if (process->state() != QProcess::NotRunning) {
            process->kill();
        }
    });

    process->start();
}

void Backend::notifyBattery(const QVariantMap& status) {
    const QVariantMap hardware = status.value(QStringLiteral("hardware")).toMap();
    const QVariant percentValue = hardware.value(QStringLiteral("battery_overview")).toMap().value(QStringLiteral("percent"));
    if (!percentValue.isValid()) {
        return;
    }
    const double percent = percentValue.toDouble();
    bool external = false;
    for (const QVariant& source : hardware.value(QStringLiteral("power_sources")).toList()) {
        external = external || source.toMap().value(QStringLiteral("online")).toBool();
    }

    auto notify = [](const QString& title, const QString& body) {
        // Needs notify-send (libnotify). Missing tool = no notification, never an error.
        QProcess::startDetached(QStringLiteral("notify-send"),
                                {QStringLiteral("--app-name=ThinkHub"), title, body});
    };
    if (!external && percent <= 15 && !m_lowNotified) {
        m_lowNotified = true;
        notify(QStringLiteral("Battery low"),
               QStringLiteral("Battery is at %1%. Connect the charger.").arg(qRound(percent)));
    }
    if (external || percent > 20) {
        m_lowNotified = false;
    }
    if (external && percent >= 100 && m_lastPercent >= 0 && m_lastPercent < 100 && !m_fullNotified) {
        m_fullNotified = true;
        notify(QStringLiteral("Battery fully charged"), QStringLiteral("You can unplug the charger."));
    }
    if (!external || percent < 100) {
        m_fullNotified = false;
    }
    m_lastPercent = percent;
}

void Backend::saveReport(const QString& path) {
    const QString file = path.startsWith(QLatin1String("file://")) ? QUrl(path).toLocalFile() : path;
    if (file.isEmpty()) {
        emit reportSaved(QStringLiteral("Choose a file name for the report."));
        return;
    }
    if (m_reportProcess) {
        emit reportSaved(QStringLiteral("A report is already being created."));
        return;
    }

    auto* process = new QProcess(this);
    m_reportProcess = process;
    m_reportTarget = file;
    process->setProgram(cliPath());
    process->setArguments({QStringLiteral("report")});
    process->setStandardInputFile(QProcess::nullDevice());

    connect(process, &QProcess::errorOccurred, this, [this, process](QProcess::ProcessError error) {
        if (error != QProcess::FailedToStart) {
            return;  // Crashes and timeouts are reported by finished().
        }
        process->deleteLater();
        m_reportProcess = nullptr;
        emit reportSaved(QStringLiteral("Could not start the backend: %1").arg(process->errorString()));
    });

    connect(process, &QProcess::finished, this,
            [this, process](int exitCode, QProcess::ExitStatus status) {
                const QByteArray out = process->readAllStandardOutput();
                const QString err = QString::fromUtf8(process->readAllStandardError()).trimmed();
                process->deleteLater();
                m_reportProcess = nullptr;
                if (status != QProcess::NormalExit || exitCode != 0) {
                    emit reportSaved(QStringLiteral("Could not create the report: %1")
                                         .arg(err.isEmpty() ? QStringLiteral("backend exited with code %1").arg(exitCode) : err));
                    return;
                }
                emit reportSaved(writeReport(m_reportTarget, out));
            });

    QTimer::singleShot(kReadTimeoutMs, process, [process] {
        if (process->state() != QProcess::NotRunning) {
            process->kill();
        }
    });

    process->start();
}

QString Backend::writeReport(const QString& file, const QByteArray& contents) {
    QSaveFile output(file);
    output.setPermissions(QFileDevice::ReadOwner | QFileDevice::WriteOwner);
    if (!output.open(QIODevice::WriteOnly)) {
        return QStringLiteral("Cannot write %1: %2").arg(file, output.errorString());
    }
    output.write(contents);
    if (!output.commit()) {
        return QStringLiteral("Cannot save the report: %1").arg(output.errorString());
    }
    return {};
}

void Backend::readBios() {
    if (m_biosProcess) {
        emit biosRead({}, QStringLiteral("Already waiting for administrator approval."));
        return;
    }
    auto* process = new QProcess(this);
    m_biosProcess = process;
    process->setProgram(cliPath());
    process->setArguments({QStringLiteral("firmware"), QStringLiteral("bios"), QStringLiteral("--authorized")});
    process->setStandardInputFile(QProcess::nullDevice());

    connect(process, &QProcess::errorOccurred, this, [this, process](QProcess::ProcessError error) {
        if (error != QProcess::FailedToStart) {
            return;
        }
        process->deleteLater();
        m_biosProcess = nullptr;
        emit biosRead({}, QStringLiteral("Could not start the backend: %1").arg(process->errorString()));
    });

    connect(process, &QProcess::finished, this,
            [this, process](int exitCode, QProcess::ExitStatus status) {
                const QByteArray out = process->readAllStandardOutput();
                const QString err = QString::fromUtf8(process->readAllStandardError()).trimmed();
                process->deleteLater();
                m_biosProcess = nullptr;
                if (status != QProcess::NormalExit || exitCode != 0) {
                    // Exit 126 means the approval dialog was cancelled; the CLI explains that on stderr.
                    emit biosRead({}, err.isEmpty() ? QStringLiteral("Reading failed (exit code %1).").arg(exitCode) : err);
                    return;
                }
                QJsonParseError parseError;
                const QJsonDocument doc = QJsonDocument::fromJson(out, &parseError);
                if (parseError.error != QJsonParseError::NoError || !doc.isObject()) {
                    emit biosRead({}, QStringLiteral("Unexpected response from the helper: %1").arg(parseError.errorString()));
                    return;
                }
                emit biosRead(doc.object().toVariantMap(), {});
            });

    process->start();
}

void Backend::runCommand(const QStringList& args, const QString& tag) {
    if (m_commandProcess) {
        emit commandFinished(tag, QStringLiteral("Another change is still in progress."));
        return;
    }
    auto* process = new QProcess(this);
    m_commandProcess = process;
    process->setProgram(cliPath());
    process->setArguments(args);
    process->setStandardInputFile(QProcess::nullDevice());

    connect(process, &QProcess::errorOccurred, this, [this, process, tag](QProcess::ProcessError error) {
        if (error != QProcess::FailedToStart) {
            return;
        }
        process->deleteLater();
        m_commandProcess = nullptr;
        emit commandFinished(tag, QStringLiteral("Could not start the backend: %1").arg(process->errorString()));
    });

    connect(process, &QProcess::finished, this,
            [this, process, tag](int exitCode, QProcess::ExitStatus status) {
                const QString err = QString::fromUtf8(process->readAllStandardError()).trimmed();
                process->deleteLater();
                m_commandProcess = nullptr;
                if (status != QProcess::NormalExit || exitCode != 0) {
                    // The CLI prints the reason on stderr, e.g. a cancelled approval or a blocked change.
                    emit commandFinished(tag, err.isEmpty() ? QStringLiteral("The change failed (exit code %1).").arg(exitCode) : err);
                    return;
                }
                emit commandFinished(tag, {});
            });

    process->start();
}
