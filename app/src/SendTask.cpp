#include "SendTask.h"

#include "CoreJob.h"
#include "plotview_core.h"

#include <QDir>
#include <QMetaObject>
#include <QThread>

namespace {
constexpr uint32_t kChunkDelayMs = 10; // simulated serial port
}

SendTask::SendTask(QObject *parent) : QObject(parent)
{
    // progress is emitted on the worker; this connection is queued to the UI
    // thread (the context object lives there), like every outside receiver.
    connect(this, &SendTask::progress, this, [this](qint64 sent, qint64) { m_lastSent = sent; });
}

SendTask::~SendTask()
{
    if (m_thread) {
        pv_cancel_request(m_cancel);
        m_thread->wait(); // returns after the current chunk + "PU;"
        delete m_thread;
        pv_cancel_free(m_cancel);
    }
}

void SendTask::onProgress(void *user, const PvProgress *p)
{
    // Worker thread. Must not throw: we are inside a Rust call.
    auto *self = static_cast<SendTask *>(user);
    emit self->progress(qint64(p->bytes_sent), qint64(p->bytes_total));
}

bool SendTask::start(std::shared_ptr<const CoreJob> job, const QString &path)
{
    if (m_thread || !job)
        return false;

    m_cancel = pv_cancel_new();
    m_lastSent = 0;
    PvCancel *cancel = m_cancel;
    const QByteArray utf8Path = QDir::toNativeSeparators(path).toUtf8();

    // The lambda owns a reference to the job, so it stays alive for the whole
    // send even if the window opens another file meanwhile.
    m_thread = QThread::create([this, job, utf8Path, cancel] {
        char err[256] = {};
        const PvStatus status = pv_job_send_to_file(job->handle(), utf8Path.constData(),
                                                    kChunkDelayMs, cancel,
                                                    &SendTask::onProgress, this, err, sizeof err);
        Outcome outcome = Outcome::Failed;
        QString message;
        if (status == PV_STATUS_OK)
            outcome = Outcome::Done;
        else if (status == PV_STATUS_CANCELLED)
            outcome = Outcome::Cancelled;
        else if (status == PV_STATUS_IO_ERROR)
            message = QString::fromUtf8(err);
        else
            message = QStringLiteral("send failed (status %1)").arg(int(status));

        // Queued behind the last progress update; runs on the UI thread.
        // Dropped if the task is destroyed first (its destructor cleans up).
        QMetaObject::invokeMethod(
            this,
            [this, outcome, message] {
                m_thread->wait();
                delete m_thread;
                m_thread = nullptr;
                pv_cancel_free(m_cancel);
                m_cancel = nullptr;
                emit finished(outcome, m_lastSent, message);
            },
            Qt::QueuedConnection);
    });
    m_thread->start();
    return true;
}

void SendTask::cancel()
{
    if (m_cancel)
        pv_cancel_request(m_cancel);
}
