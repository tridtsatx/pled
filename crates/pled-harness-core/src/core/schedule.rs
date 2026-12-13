//! Mutating cron and monitor requests, including persistence and client events.

use pled_harness_types::{CronJobId, CronSchedule, Event, MonitorId, Reply};

use crate::session::Session;

pub(super) async fn add_job(
    session: &Session,
    name: String,
    schedule: CronSchedule,
    prompt: String,
) -> Reply {
    match session
        .scheduler
        .add_job(name, schedule, prompt, pled_harness_types::time::now_ms())
    {
        Ok(job) => {
            if let Err(e) = session.store.upsert_cron_job(&session.id, &job).await {
                log::warn!("failed to persist cron job {}: {e}", job.id);
            }
            session.events.emit(Event::CronUpdated(job));
            Reply::CronJobs {
                jobs: session.scheduler.jobs(),
            }
        }
        Err(e) => Reply::Error {
            message: e.to_string(),
        },
    }
}

pub(super) async fn remove_job(session: &Session, id: CronJobId) -> Reply {
    match session.scheduler.remove_job(&id) {
        Ok(()) => {
            if let Err(e) = session.store.delete_cron_job(&id).await {
                log::warn!("failed to delete cron job {id}: {e}");
            }
            session.events.emit(Event::CronRemoved(id));
            Reply::CronJobs {
                jobs: session.scheduler.jobs(),
            }
        }
        Err(e) => Reply::Error {
            message: e.to_string(),
        },
    }
}

pub(super) async fn set_enabled(session: &Session, id: CronJobId, enabled: bool) -> Reply {
    match session
        .scheduler
        .set_enabled(&id, enabled, pled_harness_types::time::now_ms())
    {
        Ok(job) => {
            if let Err(e) = session.store.upsert_cron_job(&session.id, &job).await {
                log::warn!("failed to persist cron job {}: {e}", job.id);
            }
            session.events.emit(Event::CronUpdated(job));
            Reply::CronJobs {
                jobs: session.scheduler.jobs(),
            }
        }
        Err(e) => Reply::Error {
            message: e.to_string(),
        },
    }
}

pub(super) fn run_now(session: &Session, id: CronJobId) -> Reply {
    match session
        .scheduler
        .run_now(&id, pled_harness_types::time::now_ms())
    {
        Ok(job) => {
            session.events.emit(Event::CronUpdated(job));
            Reply::CronJobs {
                jobs: session.scheduler.jobs(),
            }
        }
        Err(e) => Reply::Error {
            message: e.to_string(),
        },
    }
}

pub(super) fn stop_monitor(session: &Session, id: MonitorId) -> Reply {
    match session.scheduler.stop_monitor(&id) {
        Ok(info) => {
            session.publish_monitor(info);
            Reply::Monitors {
                monitors: session.scheduler.monitors(),
            }
        }
        Err(e) => Reply::Error {
            message: e.to_string(),
        },
    }
}
