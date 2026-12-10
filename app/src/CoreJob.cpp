#include "CoreJob.h"

#include "plotview_core.h"

CoreJob::ParseResult CoreJob::parse(const QByteArray &hpgl)
{
    ParseResult result;
    PvJob *job = nullptr;
    PvParseError err{};
    const PvStatus status = pv_job_parse(reinterpret_cast<const uint8_t *>(hpgl.constData()),
                                         static_cast<size_t>(hpgl.size()), &job, &err);
    switch (status) {
    case PV_STATUS_OK:
        result.job.reset(new CoreJob(job));
        break;
    case PV_STATUS_PARSE_ERROR:
        result.error = QString::fromUtf8(err.message);
        result.offset = static_cast<qsizetype>(err.offset);
        break;
    default:
        result.error = QStringLiteral("internal error in the core (status %1)").arg(int(status));
        break;
    }
    return result;
}

CoreJob::CoreJob(PvJob *job) : m_job(job)
{
    // The arrays below are borrowed from the job (valid until pv_job_free);
    // copy them once into Qt types so drawing needs no conversion per frame.
    const size_t cutCount = pv_job_cut_count(m_job);
    m_cuts.reserve(qsizetype(cutCount));
    m_cutBounds.reserve(qsizetype(cutCount));
    QRectF extent;
    for (size_t i = 0; i < cutCount; ++i) {
        size_t len = 0;
        const PvPointMm *pts = pv_job_cut(m_job, i, &len, nullptr);
        QPolygonF poly;
        poly.reserve(qsizetype(len));
        for (size_t k = 0; k < len; ++k)
            poly.append(QPointF(pts[k].x, pts[k].y));
        const QRectF b = poly.boundingRect();
        m_cutBounds.append(b);
        extent = extent.isNull() ? b : extent.united(b);
        m_segmentCount += len > 0 ? qsizetype(len - 1) : 0;
        m_cuts.append(std::move(poly));
    }

    size_t travelCount = 0;
    const PvSegment *segs = pv_job_travels(m_job, &travelCount);
    m_travels.reserve(qsizetype(travelCount));
    for (size_t i = 0; i < travelCount; ++i) {
        const QLineF line(segs[i].from.x, segs[i].from.y, segs[i].to.x, segs[i].to.y);
        m_travels.append(line);
        const QRectF b = QRectF(line.p1(), line.p2()).normalized();
        extent = extent.isNull() ? b : extent.united(b);
    }

    PvBBox bb{};
    if (pv_job_bbox(m_job, &bb))
        m_bbox = QRectF(QPointF(bb.min_x, bb.min_y), QPointF(bb.max_x, bb.max_y));
    m_extent = extent;
}

CoreJob::~CoreJob()
{
    pv_job_free(m_job);
}
