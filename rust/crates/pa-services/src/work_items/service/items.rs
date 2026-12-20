//! The folder's items in insertion order (Node's `Map`), each with an identity.
//!
//! Node compares item objects (`this.items.get(id) !== item`) to learn that an item was removed or
//! replaced while a command awaited. Each entry carries a `uid` for the same check.

use pa_domain::company::work_items::model::StoredWorkItem;

/// One item and its identity.
struct Entry {
    uid: u64,
    item: StoredWorkItem,
}

/// An item as it was when a task took it: valid while `Items::is_current` holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ItemRef {
    pub id: String,
    uid: u64,
}

/// `Map<string, StoredWorkItem>`.
#[derive(Default)]
pub(super) struct Items {
    entries: Vec<Entry>,
    next_uid: u64,
}

impl Items {
    pub(super) fn get(&self, id: &str) -> Option<&StoredWorkItem> {
        self.entries
            .iter()
            .find(|entry| entry.item.id == id)
            .map(|entry| &entry.item)
    }

    pub(super) fn get_mut(&mut self, id: &str) -> Option<&mut StoredWorkItem> {
        self.entries
            .iter_mut()
            .find(|entry| entry.item.id == id)
            .map(|entry| &mut entry.item)
    }

    /// The item's identity now.
    pub(super) fn item_ref(&self, id: &str) -> Option<ItemRef> {
        self.entries
            .iter()
            .find(|entry| entry.item.id == id)
            .map(|entry| ItemRef {
                id: id.to_owned(),
                uid: entry.uid,
            })
    }

    /// Whether the item is still the one `item_ref` named.
    pub(super) fn is_current(&self, item: &ItemRef) -> bool {
        self.item_ref(&item.id).as_ref() == Some(item)
    }

    /// `Map.set`: an existing id keeps its place and gets a new identity.
    pub(super) fn insert(&mut self, item: StoredWorkItem) {
        self.next_uid += 1;
        let uid = self.next_uid;
        match self
            .entries
            .iter_mut()
            .find(|entry| entry.item.id == item.id)
        {
            Some(entry) => *entry = Entry { uid, item },
            None => self.entries.push(Entry { uid, item }),
        }
    }

    pub(super) fn remove(&mut self, id: &str) -> Option<StoredWorkItem> {
        let index = self.entries.iter().position(|entry| entry.item.id == id)?;
        Some(self.entries.remove(index).item)
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = &StoredWorkItem> {
        self.entries.iter().map(|entry| &entry.item)
    }
}
