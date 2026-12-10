#include "PlotCanvas.h"

#include "CoreJob.h"

#include <QElapsedTimer>
#include <QLoggingCategory>
#include <QMouseEvent>
#include <QPainter>
#include <QWheelEvent>

#include <algorithm>
#include <cmath>

Q_LOGGING_CATEGORY(lcCanvas, "plotview.canvas", QtWarningMsg)

namespace {

constexpr int kRuler = 24;        // ruler thickness, logical px
constexpr double kMinScale = 1e-3; // px per mm
constexpr double kMaxScale = 1e4;
constexpr int kSettleMs = 50;

const QColor kBackground(0xfb, 0xfb, 0xf9);
const QColor kGridMinor(0xec, 0xec, 0xe8);
const QColor kGridMajor(0xd0, 0xd0, 0xca);
const QColor kAxis(0xa8, 0xa8, 0xa0);
const QColor kCut(0x1d, 0x3f, 0x8c);
const QColor kTravel(0xc0, 0x50, 0x40);
const QColor kBBox(0xd9, 0x77, 0x06);
const QColor kRulerBg(0xee, 0xee, 0xea);
const QColor kRulerFg(0x55, 0x55, 0x50);

// Smallest of {1,2,5} x 10^n that is >= minimum.
double niceStep(double minimum)
{
    const double p = std::pow(10.0, std::floor(std::log10(minimum)));
    for (double m : {1.0, 2.0, 5.0, 10.0}) {
        if (m * p >= minimum)
            return m * p;
    }
    return 10.0 * p;
}

// Next power of ten above a {1,2,5} x 10^n step: every 10th, 5th or 2nd line.
double majorStep(double step)
{
    return std::pow(10.0, std::floor(std::log10(step) + 1e-9) + 1.0);
}

QString formatMm(double v, double step)
{
    const int decimals = std::max(0, int(-std::floor(std::log10(step) + 1e-9)));
    if (std::abs(v) < step * 1e-6)
        v = 0; // avoid "-0"
    return QString::number(v, 'f', decimals);
}

// Lines on a 1-device-pixel grid look crisp at any devicePixelRatio.
double snap(double logical, double dpr)
{
    return (std::floor(logical * dpr) + 0.5) / dpr;
}

bool overlaps(const QRectF &a, const QRectF &b)
{
    // QRectF::intersects is false for zero-width boxes (straight lines).
    return a.left() <= b.right() && b.left() <= a.right() && a.top() <= b.bottom()
           && b.top() <= a.bottom();
}

} // namespace

PlotCanvas::PlotCanvas(QWidget *parent) : QWidget(parent)
{
    setAttribute(Qt::WA_OpaquePaintEvent);
    setMouseTracking(true);
    setFocusPolicy(Qt::StrongFocus);
    setMinimumSize(200, 150);

    m_settle.setSingleShot(true);
    m_settle.setInterval(kSettleMs);
    connect(&m_settle, &QTimer::timeout, this, [this] {
        m_cacheValid = false;
        update();
    });
}

void PlotCanvas::setJob(std::shared_ptr<const CoreJob> job)
{
    m_job = std::move(job);
    fitToJob();
    invalidateCache();
}

void PlotCanvas::setShowTravel(bool show)
{
    if (show == m_showTravel)
        return;
    m_showTravel = show;
    invalidateCache();
}

void PlotCanvas::fitToJob()
{
    QRectF r(0, 0, 200, 150); // empty canvas: a 200 x 150 mm sheet
    if (m_job) {
        if (m_job->bbox())
            r = *m_job->bbox();
        else if (!m_job->extent().isNull())
            r = m_job->extent();
    }
    const QRectF area = plotArea();
    const double w = std::max(r.width(), 1.0);
    const double h = std::max(r.height(), 1.0);
    m_scale = std::clamp(std::min(area.width() / w, area.height() / h) * 0.9, kMinScale, kMaxScale);
    const QPointF c = r.center();
    const QPointF ac = area.center();
    m_origin = QPointF(ac.x() - c.x() * m_scale, ac.y() + c.y() * m_scale);
    viewChanged();
}

QPointF PlotCanvas::toScreen(QPointF mm) const
{
    return {m_origin.x() + mm.x() * m_scale, m_origin.y() - mm.y() * m_scale};
}

QPointF PlotCanvas::toMm(QPointF s) const
{
    return {(s.x() - m_origin.x()) / m_scale, (m_origin.y() - s.y()) / m_scale};
}

QRectF PlotCanvas::plotArea() const
{
    return QRectF(kRuler, kRuler, width() - kRuler, height() - kRuler);
}

QRectF PlotCanvas::visibleMm() const
{
    const QRectF a = plotArea();
    return QRectF(toMm(a.bottomLeft()), toMm(a.topRight())).normalized();
}

void PlotCanvas::viewChanged()
{
    m_settle.start(); // restarts while input keeps coming
    update();
}

void PlotCanvas::invalidateCache()
{
    m_cacheValid = false;
    update();
}

void PlotCanvas::resizeEvent(QResizeEvent *)
{
    invalidateCache();
}

void PlotCanvas::renderCache()
{
    QElapsedTimer timer;
    timer.start();

    const qreal dpr = devicePixelRatioF();
    const QSize px = (QSizeF(size()) * dpr).toSize();
    if (m_cache.size() != px)
        m_cache = QImage(px, QImage::Format_ARGB32_Premultiplied);
    m_cache.setDevicePixelRatio(dpr);
    m_cache.fill(Qt::transparent);
    m_cacheScale = m_scale;
    m_cacheOrigin = m_origin;
    m_cacheValid = true;
    if (!m_job)
        return;

    QPainter p(&m_cache);
    p.setRenderHint(QPainter::Antialiasing);
    p.setClipRect(plotArea());
    // mm -> logical px; cosmetic pens keep a constant on-screen width.
    p.translate(m_origin);
    p.scale(m_scale, -m_scale);

    const QRectF vis = visibleMm();
    int drawn = 0;
    if (m_showTravel) {
        QPen travel(kTravel, 1.0, Qt::DashLine);
        travel.setCosmetic(true);
        travel.setDashPattern({4, 4});
        p.setPen(travel);
        p.drawLines(m_job->travels());
    }

    QPen cut(kCut, 1.5);
    cut.setCosmetic(true);
    cut.setJoinStyle(Qt::RoundJoin);
    cut.setCapStyle(Qt::RoundCap);
    p.setPen(cut);
    const auto &cuts = m_job->cuts();
    const auto &bounds = m_job->cutBounds();
    for (qsizetype i = 0; i < cuts.size(); ++i) {
        if (!overlaps(bounds[i], vis))
            continue;
        p.drawPolyline(cuts[i]);
        ++drawn;
    }
    // printf form: the streaming form trips clang's -Wpedantic on the macro.
    qCDebug(lcCanvas, "cache rendered: %d paths in %lld ms", drawn, qint64(timer.elapsed()));
}

void PlotCanvas::paintEvent(QPaintEvent *)
{
    if (!m_cacheValid || !qFuzzyCompare(m_cache.devicePixelRatio(), devicePixelRatioF()))
        renderCache();

    QPainter p(this);
    p.fillRect(rect(), kBackground);

    const double step = niceStep(8.0 / m_scale); // grid lines >= 8 px apart
    drawGrid(p, step);

    // Cached geometry, mapped from the view it was rendered at to the current
    // one (identity unless a pan/zoom is still settling).
    p.save();
    p.setClipRect(plotArea());
    if (m_cacheScale == m_scale && m_cacheOrigin == m_origin) {
        p.drawImage(QPointF(0, 0), m_cache);
    } else {
        p.setRenderHint(QPainter::SmoothPixmapTransform);
        const double k = m_scale / m_cacheScale;
        p.translate(m_origin);
        p.scale(k, k);
        p.translate(-m_cacheOrigin);
        p.drawImage(QPointF(0, 0), m_cache);
    }
    p.restore();

    drawBBox(p);
    drawRulers(p, step);
}

void PlotCanvas::drawGrid(QPainter &p, double step) const
{
    const qreal dpr = devicePixelRatioF();
    const QRectF area = plotArea();
    const QRectF vis = visibleMm();
    const long long every = std::llround(majorStep(step) / step);

    p.save();
    p.setClipRect(area);
    p.setRenderHint(QPainter::Antialiasing, false);
    QPen pen;
    pen.setWidth(0); // 1 device pixel
    pen.setCosmetic(true);

    for (long long k = std::llround(std::ceil(vis.left() / step)); k * step <= vis.right(); ++k) {
        const double x = snap(toScreen({k * step, 0}).x(), dpr);
        pen.setColor(k == 0 ? kAxis : (k % every == 0 ? kGridMajor : kGridMinor));
        p.setPen(pen);
        p.drawLine(QPointF(x, area.top()), QPointF(x, area.bottom()));
    }
    for (long long k = std::llround(std::ceil(vis.top() / step)); k * step <= vis.bottom(); ++k) {
        const double y = snap(toScreen({0, k * step}).y(), dpr);
        pen.setColor(k == 0 ? kAxis : (k % every == 0 ? kGridMajor : kGridMinor));
        p.setPen(pen);
        p.drawLine(QPointF(area.left(), y), QPointF(area.right(), y));
    }
    p.restore();
}

void PlotCanvas::drawBBox(QPainter &p) const
{
    if (!m_job || !m_job->bbox())
        return;
    const QRectF bb = *m_job->bbox();
    const QRectF r = QRectF(toScreen(bb.topLeft()), toScreen(bb.bottomRight())).normalized();

    p.save();
    p.setClipRect(plotArea());
    QPen pen(kBBox, 1.0, Qt::DashLine);
    pen.setCosmetic(true);
    pen.setDashPattern({6, 3});
    p.setPen(pen);
    p.setBrush(Qt::NoBrush);
    p.drawRect(r);

    const QString label = QStringLiteral("%1 × %2 mm")
                              .arg(bb.width(), 0, 'f', 1)
                              .arg(bb.height(), 0, 'f', 1);
    QFont f = font();
    f.setPointSizeF(f.pointSizeF() * 0.95);
    p.setFont(f);
    const QFontMetricsF fm(f);
    QRectF box(0, 0, fm.horizontalAdvance(label) + 8, fm.height() + 2);
    // Above the top-left corner; inside it if that would hit the ruler.
    box.moveBottomLeft(r.topLeft() + QPointF(0, -3));
    if (box.top() < plotArea().top())
        box.moveTopLeft(r.topLeft() + QPointF(0, 3));
    p.setPen(Qt::NoPen);
    p.setBrush(QColor(255, 255, 255, 220));
    p.drawRoundedRect(box, 3, 3);
    p.setPen(kBBox.darker(130));
    p.drawText(box, Qt::AlignCenter, label);
    p.restore();
}

void PlotCanvas::drawRulers(QPainter &p, double step) const
{
    const qreal dpr = devicePixelRatioF();
    const QRectF vis = visibleMm();
    const double labelStep = niceStep(70.0 / m_scale); // labels >= 70 px apart
    const long long every = std::llround(majorStep(step) / step);

    p.save();
    p.setRenderHint(QPainter::Antialiasing, false);
    p.fillRect(QRectF(0, 0, width(), kRuler), kRulerBg);
    p.fillRect(QRectF(0, 0, kRuler, height()), kRulerBg);

    QFont f = font();
    f.setPointSizeF(std::max(6.0, f.pointSizeF() * 0.8));
    p.setFont(f);
    QPen pen(kRulerFg);
    pen.setWidth(0);
    pen.setCosmetic(true);
    p.setPen(pen);

    // Top ruler.
    p.setClipRect(QRectF(kRuler, 0, width() - kRuler, kRuler));
    for (long long k = std::llround(std::ceil(vis.left() / step)); k * step <= vis.right(); ++k) {
        const double x = snap(toScreen({k * step, 0}).x(), dpr);
        const double len = k % every == 0 ? 8 : 4;
        p.drawLine(QPointF(x, kRuler - len), QPointF(x, kRuler));
    }
    for (long long k = std::llround(std::ceil(vis.left() / labelStep)); k * labelStep <= vis.right(); ++k) {
        const double v = k * labelStep;
        const double x = snap(toScreen({v, 0}).x(), dpr);
        p.drawLine(QPointF(x, 2), QPointF(x, kRuler));
        p.drawText(QPointF(x + 3, 11), formatMm(v, labelStep));
    }

    // Left ruler (labels rotated to read bottom-up).
    p.setClipRect(QRectF(0, kRuler, kRuler, height() - kRuler));
    for (long long k = std::llround(std::ceil(vis.top() / step)); k * step <= vis.bottom(); ++k) {
        const double y = snap(toScreen({0, k * step}).y(), dpr);
        const double len = k % every == 0 ? 8 : 4;
        p.drawLine(QPointF(kRuler - len, y), QPointF(kRuler, y));
    }
    for (long long k = std::llround(std::ceil(vis.top() / labelStep)); k * labelStep <= vis.bottom(); ++k) {
        const double v = k * labelStep;
        const double y = snap(toScreen({0, v}).y(), dpr);
        p.drawLine(QPointF(2, y), QPointF(kRuler, y));
        p.save();
        p.translate(11, y - 3);
        p.rotate(-90);
        p.drawText(QPointF(0, 0), formatMm(v, labelStep));
        p.restore();
    }

    // Corner and ruler edges.
    p.setClipping(false);
    p.fillRect(QRectF(0, 0, kRuler, kRuler), kRulerBg);
    p.setPen(QPen(kGridMajor, 0));
    p.drawLine(QPointF(kRuler - 0.5, 0), QPointF(kRuler - 0.5, height()));
    p.drawLine(QPointF(0, kRuler - 0.5), QPointF(width(), kRuler - 0.5));
    p.setPen(kRulerFg);
    p.drawText(QRectF(0, 0, kRuler, kRuler), Qt::AlignCenter, QStringLiteral("mm"));
    p.restore();
}

void PlotCanvas::wheelEvent(QWheelEvent *e)
{
    const QPointF pos = e->position();
    const QPointF mm = toMm(pos); // keep this point under the cursor
    const double factor = std::pow(1.0015, e->angleDelta().y());
    m_scale = std::clamp(m_scale * factor, kMinScale, kMaxScale);
    m_origin = QPointF(pos.x() - mm.x() * m_scale, pos.y() + mm.y() * m_scale);
    viewChanged();
    e->accept();
}

void PlotCanvas::mousePressEvent(QMouseEvent *e)
{
    if (e->button() == Qt::LeftButton || e->button() == Qt::MiddleButton) {
        m_dragging = true;
        m_lastMouse = e->position();
        setCursor(Qt::ClosedHandCursor);
        e->accept();
        return;
    }
    QWidget::mousePressEvent(e);
}

void PlotCanvas::mouseMoveEvent(QMouseEvent *e)
{
    if (m_dragging) {
        m_origin += e->position() - m_lastMouse;
        m_lastMouse = e->position();
        viewChanged();
    }
    emit cursorMoved(toMm(e->position()));
}

void PlotCanvas::mouseReleaseEvent(QMouseEvent *e)
{
    if (m_dragging && !(e->buttons() & (Qt::LeftButton | Qt::MiddleButton))) {
        m_dragging = false;
        unsetCursor();
    }
}
