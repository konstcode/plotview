#pragma once

#include <QObject>
#include <QString>

#include <memory>

class CoreJob;
class QThread;
struct PvCancel;
struct PvProgress;

// Runs pv_job_send_to_file on a worker thread. Lives on the UI thread, so
// its signals arrive there (queued across threads automatically).
class SendTask : public QObject
{
    Q_OBJECT
public:
    enum class Outcome { Done, Cancelled, Failed };
    Q_ENUM(Outcome)

    explicit SendTask(QObject *parent = nullptr);
    ~SendTask() override; // cancels and waits (at most one chunk)

    bool isRunning() const { return m_thread != nullptr; }

    // Starts sending; returns false if a send is already running.
    // The task keeps `job` alive until the send has returned.
    bool start(std::shared_ptr<const CoreJob> job, const QString &path);
    void cancel();

signals:
    void progress(qint64 bytesSent, qint64 bytesTotal);
    // `message` is the I/O error text for Failed, empty otherwise.
    void finished(SendTask::Outcome outcome, qint64 bytesSent, QString message);

private:
    static void onProgress(void *user, const PvProgress *p);

    QThread *m_thread = nullptr;
    PvCancel *m_cancel = nullptr;
    qint64 m_lastSent = 0; // UI thread copy of the latest progress
};
