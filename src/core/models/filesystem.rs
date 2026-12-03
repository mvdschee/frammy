use crate::newtype;

// --- SAFEPATH ---
newtype!(
/// Safe path is a constructed string that has been through
/// validation that it can escape its base
/// no further checks are needed it is safe to use
///
/// It doens't validated that the file exist only that the path is safe to use
   SafePath(String));

impl From<String> for SafePath {
	fn from(s: String) -> Self {
		SafePath(s)
	}
}
