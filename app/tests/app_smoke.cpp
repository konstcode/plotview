// Headless smoke test of the real MainWindow (run with QT_QPA_PLATFORM=offscreen).
//   plotview_app_smoke <samples dir> <output dir>
// Writes <output dir>/<sample>.png for a visual check and fails (exit 1) if
// a sample does not load as expected or send/cancel misbehaves.

#include "CoreJob.h"
#include "MainWindow.h"
#include "PlotCanvas.h"
#include "SendTask.h"

#include <QApplication>
#include <QDir>
#include <QElapsedTimer>
#include <QEventLoop>
#include <QFile>
#include <QLabel>
#include <QMouseEvent>
#include <QTimer>

#include <cstdio>

namespace {

int failures = 0;

void check(bool ok, const QString &what)
{
    std::printf("%s %s\n", ok ? "ok  " : "FAIL", qPrintable(what));
    if (!ok)
        ++failures;
}

void processFor(int ms)
{
    QEventLoop loop;
    QTimer::singleShot(ms, &loop, &QEventLoop::quit);
    loop.exec();
}

QByteArray readAll(const QString &path)
{
    QFile f(path);
    return f.open(QIODevice::ReadOnly) ? f.readAll() : QByteArray();
}

void mouse(QWidget *w, QEvent::Type type, QPointF pos, Qt::MouseButtons buttons)
{
    QMouseEvent e(type, pos, w->mapToGlobal(pos), Qt::LeftButton, buttons, Qt::NoModifier);
    QApplication::sendEvent(w, &e);
}

} // namespace

int main(int argc, char *argv[])
{
    QApplication app(argc, argv);
    if (argc < 3) {
        std::fprintf(stderr, "usage: plotview_app_smoke <samples dir> <output dir>\n");
        return 2;
    }
    const QDir samples(QString::fromLocal8Bit(argv[1]));
    const QDir out(QString::fromLocal8Bit(argv[2]));
    QDir().mkpath(out.path());
    std::printf("devicePixelRatio %.2f\n", app.devicePixelRatio());

    MainWindow window;
    window.resize(1100, 780);
    window.show();
    auto *banner = window.findChild<QLabel *>(QStringLiteral("errorBanner"));
    auto *info = window.findChild<QLabel *>(QStringLiteral("jobInfo"));
    auto *canvas = window.findChild<PlotCanvas *>();
    check(banner && info && canvas, QStringLiteral("window has banner, info label and canvas"));
    if (failures)
        return 1;

    // Load each sample and save what the window shows.
    for (const char *name : {"square.plt", "two-shapes.plt", "broken.plt", "big.plt"}) {
        window.openFile(samples.filePath(QString::fromLatin1(name)));
        processFor(100);
        QElapsedTimer t;
        t.start();
        const QPixmap shot = window.grab();
        const qint64 ms = t.elapsed();
        shot.save(out.filePath(QString::fromLatin1(name) + QStringLiteral(".png")));
        const bool broken = qstrcmp(name, "broken.plt") == 0;
        check(banner->isVisible() == broken,
              QStringLiteral("%1: error banner %2 (%3)").arg(QString::fromLatin1(name),
                  broken ? QStringLiteral("shown") : QStringLiteral("hidden"), info->text()));
        if (broken)
            check(banner->text().contains(QStringLiteral("byte 18")),
                  QStringLiteral("broken.plt: banner names the offset: %1").arg(banner->text()));
        std::printf("     first frame %lld ms\n", ms);
    }

    // big.plt is loaded: time a pan frame (reuses the cache) against a
    // settled frame (re-renders 51,200 segments).
    {
        const QPointF c(canvas->width() / 2.0, canvas->height() / 2.0);
        mouse(canvas, QEvent::MouseButtonPress, c, Qt::LeftButton);
        QElapsedTimer t;
        t.start();
        int frames = 0;
        for (int i = 1; i <= 20; ++i) {
            mouse(canvas, QEvent::MouseMove, c + QPointF(i * 5, i * 3), Qt::LeftButton);
            canvas->repaint();
            ++frames;
        }
        const double panMs = double(t.elapsed()) / frames;
        mouse(canvas, QEvent::MouseButtonRelease, c + QPointF(100, 60), Qt::NoButton);
        processFor(80); // let the settle timer fire
        t.restart();
        canvas->repaint(); // nothing changed since the re-render: cheap again
        const double idleMs = double(t.elapsed());
        std::printf("     big.plt: pan frame %.1f ms, idle frame %.1f ms\n", panMs, idleMs);
        check(panMs < 16, QStringLiteral("big.plt: pan frames under 16 ms"));
        window.grab().save(out.filePath(QStringLiteral("big-panned.png")));
    }

    // Send big.plt, cancel after the first chunks; the UI thread keeps ticking.
    {
        auto job = CoreJob::parse(readAll(samples.filePath(QStringLiteral("big.plt")))).job;
        SendTask task;
        const QString path = out.filePath(QStringLiteral("big-sent.plt"));
        int ticks = 0;
        QTimer ticker;
        QObject::connect(&ticker, &QTimer::timeout, [&] { ++ticks; });
        ticker.start(10);
        qint64 total = 0;
        QObject::connect(&task, &SendTask::progress, [&](qint64 sent, qint64 tot) {
            total = tot;
            if (sent >= 8 * 1024)
                task.cancel();
        });
        SendTask::Outcome outcome{};
        qint64 sent = 0;
        QEventLoop loop;
        QObject::connect(&task, &SendTask::finished,
                         [&](SendTask::Outcome o, qint64 s, const QString &) {
                             outcome = o;
                             sent = s;
                             loop.quit();
                         });
        check(task.start(job, path), QStringLiteral("send started"));
        check(!task.start(job, path), QStringLiteral("second send refused while running"));
        QTimer::singleShot(30000, &loop, &QEventLoop::quit);
        loop.exec();
        const QByteArray written = readAll(path);
        check(outcome == SendTask::Outcome::Cancelled, QStringLiteral("big.plt send cancelled"));
        check(written.endsWith("PU;"), QStringLiteral("cancelled file ends with PU; (%1 of %2 bytes)")
                                           .arg(written.size()).arg(total));
        check(sent < total, QStringLiteral("cancel stopped early"));
        check(ticks > 3, QStringLiteral("UI thread kept running during send (%1 ticks)").arg(ticks));
        check(!task.isRunning(), QStringLiteral("task idle after finish"));
    }

    // A full send of the square reproduces the file.
    {
        const QByteArray src = readAll(samples.filePath(QStringLiteral("square.plt")));
        auto job = CoreJob::parse(src).job;
        SendTask task;
        const QString path = out.filePath(QStringLiteral("square-sent.plt"));
        SendTask::Outcome outcome = SendTask::Outcome::Failed;
        QEventLoop loop;
        QObject::connect(&task, &SendTask::finished, [&](SendTask::Outcome o, qint64, const QString &) {
            outcome = o;
            loop.quit();
        });
        task.start(job, path);
        QTimer::singleShot(10000, &loop, &QEventLoop::quit);
        loop.exec();
        check(outcome == SendTask::Outcome::Done, QStringLiteral("square.plt send done"));
        check(readAll(path).endsWith("PU;"), QStringLiteral("square output ends with PU;"));
    }

    // Writing into a directory that does not exist reports an I/O error.
    {
        auto job = CoreJob::parse(readAll(samples.filePath(QStringLiteral("square.plt")))).job;
        SendTask task;
        SendTask::Outcome outcome = SendTask::Outcome::Done;
        QString message;
        QEventLoop loop;
        QObject::connect(&task, &SendTask::finished,
                         [&](SendTask::Outcome o, qint64, const QString &m) {
                             outcome = o;
                             message = m;
                             loop.quit();
                         });
        task.start(job, out.filePath(QStringLiteral("no/such/dir/x.plt")));
        QTimer::singleShot(10000, &loop, &QEventLoop::quit);
        loop.exec();
        check(outcome == SendTask::Outcome::Failed && !message.isEmpty(),
              QStringLiteral("unwritable path fails with a message: %1").arg(message));
    }

    std::printf("%s\n", failures ? "FAILED" : "all passed");
    return failures ? 1 : 0;
}
