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
