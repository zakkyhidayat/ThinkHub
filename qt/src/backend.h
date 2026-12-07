// Runs the installed, unprivileged backend CLI and exposes its JSON status snapshot to QML.
// The GUI never runs as root and never writes hardware: it only calls `status` and `report`.
#pragma once

#include <QObject>
#include <QPointer>
#include <QProcess>
#include <QString>
#include <QVariantMap>

class Backend : public QObject {
    Q_OBJECT
    // Last good snapshot; empty until the first successful read.
    Q_PROPERTY(QVariantMap status READ status NOTIFY changed)
    // Non-empty while the newest read failed (the snapshot above is then stale).
    Q_PROPERTY(QString error READ error NOTIFY changed)

public:
    explicit Backend(QObject* parent = nullptr);

    // THINKHUB_CLI overrides the default install path (useful for a development build).
    static QString cliPath();

    QVariantMap status() const { return m_status; }
    QString error() const { return m_error; }

    // Creates the redacted diagnostic report in the background and writes it to `path` (a local
    // path or file:// URL) with owner-only permissions. Result arrives via reportSaved().
    Q_INVOKABLE void saveReport(const QString& path);

    // Reads the BIOS option values through `firmware bios --authorized`. This asks for administrator
    // approval (polkit) and can wait for the user, so it has no timeout. Result arrives via biosRead().
    Q_INVOKABLE void readBios();

    // Runs one CLI command that may ask for administrator approval; no timeout while the user decides.
    // Result arrives via commandFinished(). One command runs at a time.
    Q_INVOKABLE void runCommand(const QStringList& args, const QString& tag);

public slots:
    // Starts one `status` read; ignored while a previous read is still running.
    void refresh();

signals:
    void changed();
    // Empty string on success, otherwise a message for the user.
    void reportSaved(const QString& error);
    // On success `error` is empty and `bios` holds the parsed helper output.
    void biosRead(const QVariantMap& bios, const QString& error);
    // Empty error means the command succeeded.
    void commandFinished(const QString& tag, const QString& error);

private:
    void fail(const QString& message);
    void notifyBattery(const QVariantMap& status);
    static QString writeReport(const QString& file, const QByteArray& contents);

    QPointer<QProcess> m_process;
    QPointer<QProcess> m_reportProcess;
    QPointer<QProcess> m_biosProcess;
    QPointer<QProcess> m_commandProcess;
    QString m_reportTarget;
    QVariantMap m_status;
    QString m_error;
    double m_lastPercent = -1;
    bool m_lowNotified = false;
    bool m_fullNotified = false;
};
