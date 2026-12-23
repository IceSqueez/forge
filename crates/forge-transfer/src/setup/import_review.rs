use crate::documents::closure::ClosureRegistries;
use crate::pack::ExecutableContent;
use crate::pack::import_review::executable_content;
use crate::setup::documents::SetupDocuments;

pub fn setup_executable_content(
    documents: &SetupDocuments,
    registries: ClosureRegistries<'_>,
) -> Vec<ExecutableContent> {
    executable_content(&documents.configuration, registries.sub_actions)
}
