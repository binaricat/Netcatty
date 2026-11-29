// Generated from linux-command reference docs; Linux-only.
export default {
  name: "ipcrm",
  description: "Delete message queues, semaphore sets, or shared memory identifiers",
  options: [
    { name: "-m", description: "Delete the shared memory identifier SharedMemoryID; the segment and data structures are removed after the last detach.", args: { name: "SharedMemoryID" } },
    { name: "-M", description: "Delete the shared memory identifier created with key SharedMemoryKey; related segment and data structures are removed after the last detach.", args: { name: "SharedMemoryKey" } },
    { name: "-q", description: "Delete the message queue identifier MessageID and its associated queue and data structures.", args: { name: "MessageID" } },
    { name: "-Q", description: "Delete the message queue identifier created with key MessageKey and its queue and data structures.", args: { name: "MessageKey" } },
    { name: "-s", description: "Delete the semaphore identifier SemaphoreID and its associated semaphore set and data structures.", args: { name: "SemaphoreID" } },
    { name: "-S", description: "Delete the semaphore identifier created with key SemaphoreKey and its semaphore set and data structures.", args: { name: "SemaphoreKey" } },
  ],
};
