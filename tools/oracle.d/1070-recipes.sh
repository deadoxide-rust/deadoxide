# every craftRecipe script (ScriptManager craftRecipe buckets: CraftRecipe.Load, OnScriptsLoaded, the ported part of
# OnPostWorldDictionaryInit) as the booted server holds it
sel recipes && server_case recipes RecipesProbe
