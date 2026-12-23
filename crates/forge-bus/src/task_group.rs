use tokio::task::{AbortHandle, JoinHandle};

#[derive(Default)]
pub struct TaskGroup(Vec<AbortHandle>);

impl TaskGroup {
    pub fn track(&mut self, task: JoinHandle<()>) {
        self.0.push(task.abort_handle());
    }

    pub fn absorb(&mut self, mut other: TaskGroup) {
        self.0.append(&mut other.0);
    }

    pub fn abort_all(&self) {
        for task in &self.0 {
            task.abort();
        }
    }
}

impl Drop for TaskGroup {
    fn drop(&mut self) {
        self.abort_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn dropping_a_task_group_aborts_its_tasks_including_absorbed_ones() {
        let (tracked_alive, tracked_gone) = tokio::sync::oneshot::channel::<()>();
        let (absorbed_alive, absorbed_gone) = tokio::sync::oneshot::channel::<()>();
        let mut absorbed = TaskGroup::default();
        absorbed.track(tokio::spawn(async move {
            let _alive = absorbed_alive;
            std::future::pending::<()>().await;
        }));
        let mut group = TaskGroup::default();
        group.track(tokio::spawn(async move {
            let _alive = tracked_alive;
            std::future::pending::<()>().await;
        }));
        group.absorb(absorbed);
        tokio::task::yield_now().await;

        drop(group);

        assert!(tracked_gone.await.is_err());
        assert!(absorbed_gone.await.is_err());
    }
}
