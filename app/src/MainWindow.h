#pragma once

#include "SendTask.h"

#include <QMainWindow>

#include <memory>

class CoreJob;
class PlotCanvas;
class QAction;
class QLabel;
class QProgressBar;
class QPushButton;

class MainWindow : public QMainWindow
{
    Q_OBJECT
public:
    explicit MainWindow(QWidget *parent = nullptr);

    void openFile(const QString &path);

private:
    void open();
    void send();
    void showParseError(const QString &fileName, const QByteArray &bytes, const QString &message,
                        qsizetype offset);
    void updateActions();
    void onSendProgress(qint64 sent, qint64 total);
    void onSendFinished(SendTask::Outcome outcome, qint64 sent, const QString &message);

    PlotCanvas *m_canvas = nullptr;
    QLabel *m_errorBanner = nullptr;
    QLabel *m_jobInfo = nullptr;
    QLabel *m_cursorInfo = nullptr;
    QProgressBar *m_progress = nullptr;
    QPushButton *m_cancel = nullptr;

    QAction *m_sendAction = nullptr;

    std::shared_ptr<const CoreJob> m_job;
    QString m_path;
    QString m_sendPath;
    SendTask m_send;
};
