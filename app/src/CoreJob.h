#pragma once

#include <QByteArray>
#include <QLineF>
#include <QPolygonF>
#include <QRectF>
#include <QString>
#include <QVector>

#include <memory>
#include <optional>

struct PvJob;

// RAII owner of a parsed PvJob, plus one draw-ready copy of its geometry in
// Qt types. Immutable after construction; shared via shared_ptr so a send
// running on a worker thread keeps the job alive even if another file is
// opened meanwhile.
class CoreJob
{
public:
    struct ParseResult
    {
        std::shared_ptr<const CoreJob> job; // null on error
        QString error;                      // core's message, e.g. "... at byte 18"
        qsizetype offset = -1;              // byte offset of the error
    };

    static ParseResult parse(const QByteArray &hpgl);

    ~CoreJob();
    CoreJob(const CoreJob &) = delete;
    CoreJob &operator=(const CoreJob &) = delete;

    // For pv_job_send_to_file. Borrowed: valid while this object lives.
    const PvJob *handle() const { return m_job; }

    const QVector<QPolygonF> &cuts() const { return m_cuts; }
    // Bounding box of each cut path, same order as cuts(); used for culling.
    const QVector<QRectF> &cutBounds() const { return m_cutBounds; }
    const QVector<QLineF> &travels() const { return m_travels; }
    // Bounding box of the cut paths (mm, +y up); empty if there are no cuts.
    const std::optional<QRectF> &bbox() const { return m_bbox; }
    // Bounding box of everything (cuts and travels); used to fit the view.
    QRectF extent() const { return m_extent; }
    qsizetype segmentCount() const { return m_segmentCount; }

private:
    explicit CoreJob(PvJob *job);

    PvJob *m_job = nullptr;
    QVector<QPolygonF> m_cuts;
    QVector<QRectF> m_cutBounds;
    QVector<QLineF> m_travels;
    std::optional<QRectF> m_bbox;
    QRectF m_extent;
    qsizetype m_segmentCount = 0;
};
