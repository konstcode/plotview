#include <QApplication>
#include <QMainWindow>
#include <QMenuBar>
#include <QStatusBar>

#include "plotview_core.h"

int main(int argc, char *argv[])
{
    QApplication app(argc, argv);
    QApplication::setApplicationName(QStringLiteral("plotview"));

    QMainWindow window;
    window.setWindowTitle(QStringLiteral("plotview"));
    window.resize(1024, 768);

    QMenu *fileMenu = window.menuBar()->addMenu(QObject::tr("&File"));
    fileMenu->addAction(QObject::tr("&Quit"), QKeySequence::Quit, &app, &QApplication::quit);
    window.menuBar()->addMenu(QObject::tr("&View"));

    // pv_version() returns a static string owned by the core; do not free.
    window.statusBar()->showMessage(
        QObject::tr("plotview core %1").arg(QString::fromUtf8(pv_version())));

    window.show();
    return app.exec();
}
