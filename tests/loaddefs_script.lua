local function show(o) return tostring(o):gsub("@%x+", "") end
local list = getAllAnimalsDefinitions()
emit("count " .. list:size() .. " " .. tostring(AnimalDefinitions.getAnimalDefsArray():size()))
for i = 0, list:size() - 1 do
    local d = list:get(i)
    emit(table.concat({ "DEF", d:getAnimalType(), tostring(d:getGroup()), tostring(d:getBodyModelStr()), tostring(d:getBabyType()),
        d:getMinBaby(), d:getMaxBaby(), d:getWildFleeTimeUntilDeadTimer(), tostring(d:isBaby()), d:getBreeds():size(),
        tostring(AnimalDefinitions.getDef(d:getAnimalType()) == d) }, " "))
    for j = 0, d:getBreeds():size() - 1 do
        local b = d:getBreeds():get(j)
        emit(table.concat({ "BREED", b:getName(), tostring(b:getMilkType()), tostring(b:getWoolType()), tostring(b:getFeatherItem()),
            tostring(b:getRottenTexture()), tostring(b:isSoundDefined("IDLE")), tostring(b:isSoundUndefined("nothing")),
            tostring(b:isSoundDefined(nil)), tostring(d:getBreedByName(b:getName()) == b) }, " "))
    end
    emit("RANDOM " .. d:getRandomBreed():getName())
end
emit("none " .. tostring(AnimalDefinitions.getDef("nothing")) .. " " .. tostring(list:get(0):getBreedByName("nothing")))
local disorders = AnimalGenomeDefinitions.getGeneticDisorderList()
for i = 0, disorders:size() - 1 do emit("DISORDER " .. disorders:get(i)) end
AnimalDefinitions.Reset()
emit("reset " .. tostring(pcall(AnimalDefinitions.getDef, "cow")))
emit("again " .. getAllAnimalsDefinitions():size() .. " " .. tostring(getAllAnimalsDefinitions():get(0) == list:get(0)))
