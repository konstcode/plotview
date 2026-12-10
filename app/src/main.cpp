#include "MainWindow.h"

#include <QApplication>

int main(int argc, char *argv[])
{
    QApplication app(argc, argv);
    QApplication::setApplicationName(QStringLiteral("plotview"));

    MainWindow window;
    window.show();

    // Optional: plotview <file.plt> opens it straight away.
    const QStringList args = QApplication::arguments();
    if (args.size() > 1)
        window.openFile(args.at(1));

    return app.exec();
}
