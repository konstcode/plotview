#pragma once

#include <QImage>
#include <QPointF>
#include <QTimer>
#include <QWidget>

#include <memory>

class CoreJob;

// Draws a job with QPainter: millimetre grid, cut paths, travel moves, the
// bounding box with its size, and rulers along the top and left.
//
// View: `m_scale` logical pixels per mm and `m_origin`, the widget position
// of mm (0,0). Plotter +y is up, so screen y = origin.y - y * scale.
//
// Performance: the geometry (the only expensive layer) is rendered into one
// cached image at device-pixel resolution. While panning or zooming, that
// image is drawn transformed to the new view and a short timer re-renders
// it sharp once the input pauses. Grid, rulers and bbox are cheap and drawn
// exactly on every frame.
class PlotCanvas : public QWidget
{
    Q_OBJECT
public:
    explicit PlotCanvas(QWidget *parent = nullptr);

    void setJob(std::shared_ptr<const CoreJob> job);
    void setShowTravel(bool show);
    void fitToJob();

signals:
    // Mouse position in mm, for the status bar.
    void cursorMoved(QPointF mm);

protected:
    void paintEvent(QPaintEvent *) override;
    void resizeEvent(QResizeEvent *) override;
    void wheelEvent(QWheelEvent *) override;
    void mousePressEvent(QMouseEvent *) override;
    void mouseMoveEvent(QMouseEvent *) override;
    void mouseReleaseEvent(QMouseEvent *) override;

private:
    QPointF toScreen(QPointF mm) const;
    QPointF toMm(QPointF screen) const;
    QRectF plotArea() const;  // widget rect minus the rulers
    QRectF visibleMm() const; // plot area in mm (normalized, +y up)

    void viewChanged();       // pan/zoom: reuse the cache now, re-render soon
    void invalidateCache();   // content/size changed: re-render on next paint
    void renderCache();

    void drawGrid(QPainter &p, double step) const;
    void drawBBox(QPainter &p) const;
    void drawRulers(QPainter &p, double step) const;

    std::shared_ptr<const CoreJob> m_job;
    bool m_showTravel = true;

    double m_scale = 4.0; // logical px per mm
    QPointF m_origin{40, 400};

    QImage m_cache;
    double m_cacheScale = 0;
    QPointF m_cacheOrigin;
    bool m_cacheValid = false;
    QTimer m_settle; // re-render after pan/zoom pauses

    bool m_dragging = false;
    QPointF m_lastMouse;
};
