#include "MainWindow.h"

#include "CoreJob.h"
#include "PlotCanvas.h"

#include <QAction>
#include <QFile>
#include <QFileDialog>
#include <QFileInfo>
#include <QFontDatabase>
#include <QLabel>
#include <QMenuBar>
#include <QMessageBox>
#include <QProgressBar>
#include <QPushButton>
#include <QStatusBar>
#include <QToolBar>
#include <QRegularExpression>
#include <QVBoxLayout>

#include <algorithm>


MainWindow::MainWindow(QWidget *parent) : QMainWindow(parent)
{
    setWindowTitle(QStringLiteral("plotview"));
    resize(1100, 780);

    // Central area: error banner (hidden unless a parse fails) above the canvas.
    auto *central = new QWidget(this);
    auto *layout = new QVBoxLayout(central);
    layout->setContentsMargins(0, 0, 0, 0);
    layout->setSpacing(0);
    m_errorBanner = new QLabel(central);
    m_errorBanner->setObjectName(QStringLiteral("errorBanner"));
    m_errorBanner->setTextFormat(Qt::RichText);
    m_errorBanner->setTextInteractionFlags(Qt::TextSelectableByMouse);
    m_errorBanner->setWordWrap(true);
    m_errorBanner->setStyleSheet(QStringLiteral(
        "QLabel { background: #fdecea; color: #8a1c13; border-bottom: 1px solid #f1b0a8;"
        " padding: 8px 12px; }"));
    m_errorBanner->hide();
    m_canvas = new PlotCanvas(central);
    layout->addWidget(m_errorBanner);
    layout->addWidget(m_canvas, 1);
    setCentralWidget(central);

    // Actions.
    auto *openAction = new QAction(tr("&Open…"), this);
    openAction->setShortcut(QKeySequence::Open);
    connect(openAction, &QAction::triggered, this, &MainWindow::open);

    m_sendAction = new QAction(tr("&Send to Cutter…"), this);
    m_sendAction->setShortcut(QKeySequence(Qt::CTRL | Qt::SHIFT | Qt::Key_S));
    connect(m_sendAction, &QAction::triggered, this, &MainWindow::send);

    auto *quitAction = new QAction(tr("&Quit"), this);
    quitAction->setShortcut(QKeySequence::Quit);
    connect(quitAction, &QAction::triggered, this, &QWidget::close);

    auto *travelAction = new QAction(tr("Show &Travel Moves"), this);
    travelAction->setCheckable(true);
    travelAction->setChecked(true);
    travelAction->setShortcut(QKeySequence(Qt::Key_T));
    connect(travelAction, &QAction::toggled, m_canvas, &PlotCanvas::setShowTravel);

    auto *fitAction = new QAction(tr("&Fit to Window"), this);
    fitAction->setShortcut(QKeySequence(Qt::Key_F));
    connect(fitAction, &QAction::triggered, m_canvas, &PlotCanvas::fitToJob);

    QMenu *file = menuBar()->addMenu(tr("&File"));
    file->addAction(openAction);
    file->addAction(m_sendAction);
    file->addSeparator();
    file->addAction(quitAction);
    QMenu *view = menuBar()->addMenu(tr("&View"));
    view->addAction(travelAction);
    view->addAction(fitAction);

    QToolBar *tools = addToolBar(tr("Main"));
    tools->setMovable(false);
    tools->setToolButtonStyle(Qt::ToolButtonTextOnly);
    tools->addAction(openAction);
    tools->addAction(fitAction);
    tools->addAction(travelAction);
    tools->addSeparator();
    tools->addAction(m_sendAction);

    // Status bar: job summary, cursor position, and send progress + cancel.
    m_jobInfo = new QLabel(tr("Open a .plt or .hpgl file (Ctrl+O)"), this);
    m_jobInfo->setObjectName(QStringLiteral("jobInfo"));
    m_cursorInfo = new QLabel(this);
    m_cursorInfo->setMinimumWidth(170);
    m_progress = new QProgressBar(this);
    m_progress->setMaximumWidth(220);
    m_progress->setRange(0, 1000);
    m_progress->hide();
    m_cancel = new QPushButton(tr("Cancel"), this);
    m_cancel->hide();
    connect(m_cancel, &QPushButton::clicked, this, [this] {
        m_cancel->setEnabled(false);
        m_send.cancel();
    });
    statusBar()->addWidget(m_jobInfo, 1);
    statusBar()->addPermanentWidget(m_cursorInfo);
    statusBar()->addPermanentWidget(m_progress);
    statusBar()->addPermanentWidget(m_cancel);

    connect(m_canvas, &PlotCanvas::cursorMoved, this, [this](QPointF mm) {
        m_cursorInfo->setText(tr("x %1  y %2 mm").arg(mm.x(), 0, 'f', 1).arg(mm.y(), 0, 'f', 1));
    });
    connect(&m_send, &SendTask::progress, this, &MainWindow::onSendProgress);
    connect(&m_send, &SendTask::finished, this, &MainWindow::onSendFinished);

    updateActions();
}

void MainWindow::open()
{
    const QString dir = m_path.isEmpty() ? QString() : QFileInfo(m_path).absolutePath();
    const QString path = QFileDialog::getOpenFileName(
        this, tr("Open Plotter File"), dir,
        tr("HPGL files (*.plt *.hpgl *.hpg);;All files (*)"));
    if (!path.isEmpty())
        openFile(path);
}

void MainWindow::openFile(const QString &path)
{
    const QString name = QFileInfo(path).fileName();
    QFile f(path);
    if (!f.open(QIODevice::ReadOnly)) {
        QMessageBox::warning(this, tr("Open"), tr("Cannot open %1:\n%2").arg(path, f.errorString()));
        return;
    }
    const QByteArray bytes = f.readAll();
    m_path = path;
    setWindowTitle(QStringLiteral("%1 — plotview").arg(name));

    CoreJob::ParseResult result = CoreJob::parse(bytes);
    m_job = result.job;
    m_canvas->setJob(m_job);
    if (!m_job) {
        showParseError(name, bytes, result.error, result.offset);
        m_jobInfo->setText(tr("%1: not loaded (parse error)").arg(name));
    } else {
        m_errorBanner->hide();
        QString info = tr("%1 — %2 cut paths, %3 segments, %4 travel moves")
                           .arg(name)
                           .arg(m_job->cuts().size())
                           .arg(m_job->segmentCount())
                           .arg(m_job->travels().size());
        if (const auto &bb = m_job->bbox())
            info += tr(" — %1 × %2 mm").arg(bb->width(), 0, 'f', 1).arg(bb->height(), 0, 'f', 1);
        m_jobInfo->setText(info);
    }
    updateActions();
}

void MainWindow::showParseError(const QString &fileName, const QByteArray &bytes,
                                const QString &message, qsizetype offset)
{
    QString html = QStringLiteral("<b>%1</b>: %2").arg(fileName.toHtmlEscaped(), message.toHtmlEscaped());
    if (offset >= 0 && offset <= bytes.size()) {
        // Line/column (1-based) and an excerpt of that line with a caret.
        const qsizetype lineStart = bytes.lastIndexOf('\n', offset - 1) + 1;
        qsizetype lineEnd = bytes.indexOf('\n', offset);
        if (lineEnd < 0)
            lineEnd = bytes.size();
        const qsizetype line = bytes.left(lineStart).count('\n') + 1;
        const qsizetype column = offset - lineStart + 1;
        html += tr(" (line %1, column %2)").arg(line).arg(column);

        constexpr qsizetype kContext = 40;
        const qsizetype from = std::max(lineStart, offset - kContext);
        const qsizetype to = std::min(lineEnd, offset + kContext);
        QString excerpt;
        for (qsizetype i = from; i < to; ++i) {
            const char c = bytes.at(i);
            // One printable character per byte keeps the caret aligned.
            excerpt += (c >= 0x20 && c < 0x7f) ? QChar(c) : QChar(u'·');
        }
        excerpt.remove(QRegularExpression(QStringLiteral("\\s+$")));
        const QString prefix = from > lineStart ? QStringLiteral("…") : QString();
        const QString caret = QString(prefix.size() + (offset - from), u' ') + u'^';
        const QString mono = QFontDatabase::systemFont(QFontDatabase::FixedFont).family();
        html += QStringLiteral("<pre style=\"font-family:'%1', Consolas, Menlo, 'Courier New', monospace; margin:6px 0 0 0;\">%2\n%3</pre>")
                    .arg(mono, (prefix + excerpt).toHtmlEscaped(), caret);
    }
    m_errorBanner->setText(html);
    m_errorBanner->show();
}

void MainWindow::send()
{
    if (!m_job || m_send.isRunning())
        return;
    const QFileInfo src(m_path);
    const QString suggested = src.absoluteDir().filePath(src.completeBaseName() + QStringLiteral("-sent.plt"));
    const QString path = QFileDialog::getSaveFileName(
        this, tr("Send to Cutter (write to file)"), suggested,
        tr("HPGL files (*.plt *.hpgl);;All files (*)"));
    if (path.isEmpty())
        return;
    if (!m_send.start(m_job, path))
        return;
    m_sendPath = path;
    m_progress->setValue(0);
    m_progress->show();
    m_cancel->setEnabled(true);
    m_cancel->show();
    m_jobInfo->setText(tr("Sending to %1…").arg(QFileInfo(path).fileName()));
    updateActions();
}

void MainWindow::onSendProgress(qint64 sent, qint64 total)
{
    m_progress->setValue(total > 0 ? int(sent * 1000 / total) : 0);
    m_progress->setFormat(QStringLiteral("%1 / %2 KB")
                              .arg(sent / 1024.0, 0, 'f', 1)
                              .arg(total / 1024.0, 0, 'f', 1));
}

void MainWindow::onSendFinished(SendTask::Outcome outcome, qint64 sent, const QString &message)
{
    m_progress->hide();
    m_cancel->hide();
    const QString name = QFileInfo(m_sendPath).fileName();
    switch (outcome) {
    case SendTask::Outcome::Done:
        m_jobInfo->setText(tr("Sent %1 KB to %2").arg(sent / 1024.0, 0, 'f', 1).arg(name));
        break;
    case SendTask::Outcome::Cancelled:
        m_jobInfo->setText(tr("Cancelled at %1% — %2 ends with PU; (knife lifted)")
                               .arg(m_progress->value() / 10)
                               .arg(name));
        break;
    case SendTask::Outcome::Failed:
        m_jobInfo->setText(tr("Send failed"));
        QMessageBox::warning(this, tr("Send failed"), tr("Could not write %1:\n%2").arg(m_sendPath, message));
        break;
    }
    updateActions();
}

void MainWindow::updateActions()
{
    m_sendAction->setEnabled(m_job && !m_send.isRunning());
}
