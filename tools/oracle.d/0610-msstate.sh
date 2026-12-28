# msstate: MainScreenState's constructor, enter and update, ScreenElement's constructor, setY and update, the original
# class over scripted runs (screen sizes, logo sizes, scrolling/jump-back/fading elements, a resize, a totalScale
# change): the state's fields and every element's after each step
sel msstate && run_case msstate MainScreenStateProbe
